//! Number and duration formatting.

pub fn bytes(n: u64) -> String {
    const U: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1023.95 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else if v >= 99.95 {
        format!("{v:.0} {}", U[i])
    } else {
        format!("{v:.1} {}", U[i])
    }
}

/// Rate, or empty for idle so that tables stay calm.
pub fn rate(bytes_per_s: f64) -> String {
    if bytes_per_s < 1.0 { String::new() } else { format!("{}/s", bytes(bytes_per_s as u64)) }
}

/// Network link speed in decimal units, as printed on the box.
pub fn bits(bps: u64) -> String {
    match bps {
        0 => String::new(),
        n if n >= 1_000_000_000 => format!("{} Gbps", trim(n as f64 / 1e9)),
        n if n >= 1_000_000 => format!("{} Mbps", trim(n as f64 / 1e6)),
        n => format!("{} kbps", n / 1000),
    }
}

fn trim(v: f64) -> String {
    let s = format!("{v:.1}");
    s.strip_suffix(".0").map(str::to_owned).unwrap_or(s)
}

pub fn duration(secs: u64) -> String {
    let (d, h, m, s) = (secs / 86400, secs / 3600 % 24, secs / 60 % 60, secs % 60);
    match (d, h, m) {
        (0, 0, 0) => format!("{s} s"),
        (0, 0, _) => format!("{m} min {s} s"),
        (0, _, _) => format!("{h} h {m} min"),
        _ => format!("{d} d {h} h"),
    }
}

/// `1 item`, `2 items`, `2 matches`.
pub fn count(n: usize, one: &str) -> String {
    let ending = match one {
        _ if n == 1 => "",
        o if o.ends_with('s') || o.ends_with("ch") => "es",
        _ => "s",
    };
    format!("{n} {one}{ending}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts() {
        assert_eq!(
            [count(1, "match"), count(2, "match"), count(0, "key press"), count(3, "day")],
            ["1 match", "2 matches", "0 key presses", "3 days"]
        );
    }

    #[test]
    fn formats() {
        assert_eq!(
            [bytes(0), bytes(1023), bytes(1536), bytes(1 << 20), bytes(500 << 30), bytes(1048575)],
            ["0 B", "1023 B", "1.5 KB", "1.0 MB", "500 GB", "1.0 MB"]
        );
        assert_eq!([bits(1_000_000_000), bits(2_500_000_000), bits(866_700_000)], ["1 Gbps", "2.5 Gbps", "866.7 Mbps"]);
        assert_eq!([duration(59), duration(3700), duration(90_000)], ["59 s", "1 h 1 min", "1 d 1 h"]);
        assert_eq!([rate(0.4), count(1, "disk"), count(0, "disk")], ["", "1 disk", "0 disks"]);
    }
}
