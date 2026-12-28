//! Window, Direct3D 11 surface and event loop. Draws only when something
//! changed; an idle window costs next to nothing.

use crate::ui::App;
use egui_winit::winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event::{StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::{Icon, Window, WindowAttributes, WindowId},
};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Dxgi::{Common::*, *};
use windows::core::Result;

const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;

pub enum UserEvent {
    /// New data from a worker thread.
    Wake,
    /// From the notification area icon.
    Show,
    Quit,
    Access(accesskit_winit::Event),
}

impl From<accesskit_winit::Event> for UserEvent {
    fn from(e: accesskit_winit::Event) -> Self {
        UserEvent::Access(e)
    }
}

struct Surface {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    chain: IDXGISwapChain,
    target: Option<ID3D11RenderTargetView>,
    renderer: egui_directx11::Renderer,
}

impl Surface {
    fn new(hwnd: HWND, size: PhysicalSize<u32>) -> Result<Surface> {
        let (device, context) = Self::device()?;
        unsafe {
            let dxgi: IDXGIDevice = windows::core::Interface::cast(&device)?;
            let factory: IDXGIFactory = dxgi.GetAdapter()?.GetParent()?;
            let desc = DXGI_SWAP_CHAIN_DESC {
                BufferDesc: DXGI_MODE_DESC { Width: size.width.max(1), Height: size.height.max(1), Format: FORMAT, ..Default::default() },
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                OutputWindow: hwnd,
                Windowed: true.into(),
                SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
                Flags: 0,
            };
            let mut chain = None;
            factory.CreateSwapChain(&device, &desc, &mut chain).ok()?;
            let chain = chain.ok_or_else(windows::core::Error::empty)?;
            factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)?;
            let renderer = egui_directx11::Renderer::new(&device)?;
            let mut s = Surface { device, context, chain, target: None, renderer };
            s.make_target()?;
            Ok(s)
        }
    }

    /// The GPU, or the software renderer when there is none that works
    /// (virtual machines, some remote sessions, broken drivers).
    fn device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
        let mut last = windows::core::Error::empty();
        for kind in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
            let (mut d, mut c) = (None, None);
            let r = unsafe {
                D3D11CreateDevice(
                    None,
                    kind,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_SINGLETHREADED,
                    Some(&[D3D_FEATURE_LEVEL_11_0]),
                    D3D11_SDK_VERSION,
                    Some(&mut d),
                    None,
                    Some(&mut c),
                )
            };
            match (r, d, c) {
                (Ok(()), Some(d), Some(c)) => return Ok((d, c)),
                (Err(e), _, _) => last = e,
                _ => {}
            }
        }
        Err(last)
    }

    fn make_target(&mut self) -> Result<()> {
        unsafe {
            let tex: ID3D11Texture2D = self.chain.GetBuffer(0)?;
            self.device.CreateRenderTargetView(&tex, None, Some(&mut self.target))
        }
    }

    fn resize(&mut self, s: PhysicalSize<u32>) -> Result<()> {
        self.target = None;
        unsafe { self.chain.ResizeBuffers(2, s.width.max(1), s.height.max(1), FORMAT, DXGI_SWAP_CHAIN_FLAG(0))? };
        self.make_target()
    }
}

/// egui-directx11 0.13 multiplies by the zoom factor although `pixels_per_point` already
/// contains it. Everything would be drawn away from where the mouse meets it.
fn paint(
    renderer: &mut egui_directx11::Renderer,
    context: &ID3D11DeviceContext,
    target: &ID3D11RenderTargetView,
    ctx: &egui::Context,
    frame: egui_directx11::RendererOutput,
) -> Result<()> {
    let zoom = ctx.options_mut(|o| std::mem::replace(&mut o.zoom_factor, 1.0));
    let r = renderer.render(context, target, ctx, frame);
    ctx.options_mut(|o| o.zoom_factor = zoom);
    r
}

struct Shell {
    app: App,
    ctx: egui::Context,
    proxy: EventLoopProxy<UserEvent>,
    window: Option<Window>,
    winit: Option<egui_winit::State>,
    surface: Option<Surface>,
    shown: bool,
    next: Option<Instant>,
    tray: Option<crate::tray::Tray>,
    failure: Option<String>,
}

fn hwnd(w: &Window) -> HWND {
    match w.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => HWND(h.hwnd.get() as _),
        _ => HWND::default(),
    }
}

/// winit sets this once but forgets it at the next change of a Windows setting.
fn title_bar(h: HWND, dark: bool) {
    let (want, mut now) = (dark as i32, -1i32);
    unsafe {
        let _ = DwmGetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &mut now as *mut _ as *mut _, 4);
        if now != want {
            let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &want as *const _ as *const _, 4);
        }
    }
}

impl Shell {
    fn create(&mut self, el: &ActiveEventLoop) -> std::result::Result<(), String> {
        use egui_winit::winit::platform::windows::IconExtWindows;
        let mut a = WindowAttributes::default()
            .with_title(crate::ui::TITLE)
            // AccessKit needs the window hidden until its adapter exists. This also avoids a white flash.
            .with_visible(false)
            .with_window_icon(Icon::from_resource(1, None).ok())
            .with_min_inner_size(LogicalSize::new(760.0, 440.0))
            .with_inner_size(LogicalSize::new(1280.0, 820.0));
        // Keep the window on screen on small displays.
        if let Some(m) = el.primary_monitor() {
            let (s, f) = (m.size(), m.scale_factor());
            let w = (1280.0 * f).min(s.width as f64 * 0.95) as u32;
            let h = (820.0 * f).min(s.height as f64 * 0.82) as u32;
            a = a.with_inner_size(PhysicalSize::new(w, h)).with_position(PhysicalPosition::new(
                m.position().x + (s.width.saturating_sub(w) / 2) as i32,
                m.position().y + (s.height.saturating_sub(h) / 3) as i32,
            ));
        }
        let window = el.create_window(a).map_err(|e| e.to_string())?;
        let mut st =
            egui_winit::State::new(self.ctx.clone(), egui::ViewportId::ROOT, &window, Some(window.scale_factor() as f32), window.theme(), Some(8192));
        st.init_accesskit(el, &window, self.proxy.clone());
        self.surface = Some(Surface::new(hwnd(&window), window.inner_size()).map_err(|e| format!("Direct3D 11 is not available: {}", e.message()))?);
        self.winit = Some(st);
        window.request_redraw();
        self.window = Some(window);
        Ok(())
    }

    fn draw(&mut self, el: &ActiveEventLoop) {
        let (Some(w), Some(st)) = (&self.window, &mut self.winit) else { return };
        let minimized = w.is_minimized() == Some(true) || (self.shown && w.is_visible() == Some(false));
        self.app.set_background(minimized);
        if minimized {
            self.next = None;
            return;
        }
        if self.surface.is_none() {
            // The graphics driver was reset; build everything again.
            match Surface::new(hwnd(w), w.inner_size()) {
                Ok(s) => {
                    self.surface = Some(s);
                    crate::ui::theme::install_fonts(&self.ctx);
                }
                Err(_) => {
                    self.next = Some(Instant::now() + Duration::from_secs(1));
                    return;
                }
            }
        }
        let input = st.take_egui_input(w);
        let app = &mut self.app;
        let out = self.ctx.run_ui(input, |ui| app.ui(ui));
        let (frame, platform, views) = egui_directx11::split_output(out);
        st.handle_platform_output(w, platform);
        let Some(s) = &mut self.surface else { return };
        let ok = unsafe {
            if let Some(t) = &s.target {
                let c = self.app.background().to_normalized_gamma_f32();
                s.context.ClearRenderTargetView(t, &c);
            }
            s.target.as_ref().is_some_and(|t| paint(&mut s.renderer, &s.context, t, &self.ctx, frame).is_ok())
                && s.chain.Present(1, DXGI_PRESENT(0)).is_ok()
        };
        if !ok {
            self.surface = None;
            self.next = Some(Instant::now() + Duration::from_millis(300));
            return;
        }
        title_bar(hwnd(w), self.app.is_dark());
        if !self.shown {
            self.shown = true;
            w.set_visible(true);
            w.focus_window();
        }
        self.next =
            views.get(&egui::ViewportId::ROOT).map(|v| v.repaint_delay).filter(|d| *d < Duration::from_secs(3600)).map(|d| Instant::now() + d);
        if self.app.wants_exit() {
            el.exit();
        }
    }

    fn sync_tray(&mut self) {
        let want = self.app.settings().tray;
        if want && self.tray.is_none() {
            self.tray = crate::tray::Tray::new(self.proxy.clone());
        } else if !want {
            self.tray = None;
        }
    }
}

impl ApplicationHandler<UserEvent> for Shell {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_none() {
            match self.create(el) {
                // Windows sends no paint message to a hidden window, so the
                // first frame, which shows the window, is drawn from here.
                Ok(()) => self.draw(el),
                Err(e) => {
                    self.failure = Some(e);
                    el.exit();
                }
            }
        }
        self.sync_tray();
    }

    fn new_events(&mut self, _: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. })
            && let Some(w) = &self.window
        {
            self.next = None;
            w.request_redraw();
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, e: UserEvent) {
        let Some(w) = &self.window else { return };
        match e {
            UserEvent::Wake => {
                self.app.poll();
                w.request_redraw();
            }
            UserEvent::Show => {
                w.set_visible(true);
                w.set_minimized(false);
                w.focus_window();
                w.request_redraw();
            }
            UserEvent::Quit => el.exit(),
            UserEvent::Access(e) => {
                if let Some(st) = &mut self.winit {
                    match e.window_event {
                        accesskit_winit::WindowEvent::InitialTreeRequested => self.ctx.enable_accesskit(),
                        accesskit_winit::WindowEvent::ActionRequested(r) => st.on_accesskit_action_request(r),
                        accesskit_winit::WindowEvent::AccessibilityDeactivated => self.ctx.disable_accesskit(),
                    }
                    w.request_redraw();
                }
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        let (Some(w), Some(st)) = (&self.window, &mut self.winit) else { return };
        if e == WindowEvent::RedrawRequested {
            self.draw(el);
            self.sync_tray();
            return;
        }
        let r = st.on_window_event(w, &e);
        match e {
            WindowEvent::CloseRequested => {
                if self.tray.is_some() {
                    w.set_visible(false);
                    self.app.set_background(true);
                } else {
                    el.exit();
                }
            }
            WindowEvent::Resized(s) if s.width > 0 && s.height > 0 => {
                if self.surface.as_mut().is_some_and(|x| x.resize(s).is_err()) {
                    self.surface = None;
                }
                w.request_redraw();
            }
            WindowEvent::Occluded(false) | WindowEvent::Focused(_) | WindowEvent::ThemeChanged(_) => w.request_redraw(),
            _ if r.repaint => w.request_redraw(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        el.set_control_flow(match self.next {
            Some(t) => ControlFlow::WaitUntil(t),
            None => ControlFlow::Wait,
        });
    }
}

pub fn run(page: Option<&str>) -> std::result::Result<(), String> {
    let el = EventLoop::<UserEvent>::with_user_event().build().map_err(|e| e.to_string())?;
    let proxy = el.create_proxy();
    let p = std::sync::Mutex::new(proxy.clone());
    crate::sys::task::set_wake(move || {
        let _ = p.lock().unwrap().send_event(UserEvent::Wake);
    });
    let ctx = egui::Context::default();
    let app = App::new(&ctx, page);
    let mut shell = Shell { app, ctx, proxy, window: None, winit: None, surface: None, shown: false, next: None, tray: None, failure: None };
    el.run_app(&mut shell).map_err(|e| e.to_string())?;
    match shell.failure.take() {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, Rect, pos2, vec2};

    /// Draws a white rectangle and returns its edges in pixels: left, top, right, bottom.
    fn drawn(zoom: f32, scale: f32) -> [u32; 4] {
        const N: u32 = 400;
        let (device, context) = Surface::device().unwrap();
        let mut desc = D3D11_TEXTURE2D_DESC {
            Width: N,
            Height: N,
            MipLevels: 1,
            ArraySize: 1,
            Format: FORMAT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let (mut picture, mut copy, mut target) = (None, None, None);
        unsafe {
            device.CreateTexture2D(&desc, None, Some(&mut picture)).unwrap();
            (desc.Usage, desc.BindFlags, desc.CPUAccessFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32);
            device.CreateTexture2D(&desc, None, Some(&mut copy)).unwrap();
            device.CreateRenderTargetView(picture.as_ref().unwrap(), None, Some(&mut target)).unwrap();
        }
        let (picture, copy, target) = (picture.unwrap(), copy.unwrap(), target.unwrap());
        let mut renderer = egui_directx11::Renderer::new(&device).unwrap();
        let ctx = egui::Context::default();
        ctx.set_zoom_factor(zoom);
        // The zoom factor takes effect in the second frame.
        for _ in 0..2 {
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1.0, 1.0) * N as f32 / (zoom * scale))),
                ..Default::default()
            };
            input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(scale);
            let out = ctx.run_ui(input, |ui| {
                ui.painter().rect_filled(Rect::from_min_max(pos2(40.0, 20.0), pos2(120.0, 100.0)), 0.0, Color32::WHITE);
            });
            unsafe { context.ClearRenderTargetView(&target, &[0.0, 0.0, 0.0, 1.0]) };
            paint(&mut renderer, &context, &target, &ctx, egui_directx11::split_output(out).0).unwrap();
        }
        assert_eq!(ctx.zoom_factor(), zoom);
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        let mut edges = [N, N, 0, 0];
        unsafe {
            context.CopyResource(&copy, &picture);
            context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut m)).unwrap();
            for y in 0..N {
                for x in 0..N {
                    if *(m.pData as *const u8).add((y * m.RowPitch + x * 4) as usize) > 127 {
                        edges = [edges[0].min(x), edges[1].min(y), edges[2].max(x + 1), edges[3].max(y + 1)];
                    }
                }
            }
            context.Unmap(&copy, 0);
        }
        edges
    }

    #[test]
    fn drawn_where_the_mouse_is() {
        for scale in [1.0, 1.5] {
            for zoom in [0.85, 1.0, 1.15, 1.35] {
                let got = drawn(zoom, scale);
                for (g, points) in got.into_iter().zip([40.0, 20.0, 120.0, 100.0]) {
                    // egui_winit divides mouse pixels by scale * zoom.
                    assert!((g as f32 - points * scale * zoom).abs() <= 1.0, "zoom {zoom}, scale {scale}: {got:?}");
                }
            }
        }
    }
}
