//! File-name patterns: `$…$` encloses a Qt date/time format, `%title%` is the
//! title of the window active before snipping, any other `%NAME%` is an
//! environment variable (unknown names expand to nothing).
//!
//! The date/time tokens follow Qt 6.2's `QDateTime::toString` with English
//! names: `yyyy yy M MM MMM MMMM d dd ddd dddd H HH h hh m mm s ss z zzz
//! AP ap A a t`, `'quoted'` literals (`''` = one quote); other characters
//! are copied.

/// A local date and time, already broken down by the platform layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    pub year: i32,
    /// 1–12
    pub month: u32,
    /// 1–31
    pub day: u32,
    /// 0 = Monday … 6 = Sunday
    pub weekday: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub millisecond: u32,
}

/// Everything a pattern can refer to.
pub struct PatternContext<'a> {
    pub time: LocalTime,
    /// Time-zone display name for `t`.
    pub time_zone: &'a str,
    /// Title of the window that was active before snipping.
    pub title: &'a str,
    /// Environment lookup (case-insensitive on Windows).
    pub env: &'a dyn Fn(&str) -> Option<String>,
}

const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

/// Characters not allowed in Windows file names, replaced in window titles.
const ILLEGAL: &[char] = &['\\', '/', ':', '*', '?', '"', '<', '>', '|'];

/// The reference's default file name (without extension).
pub const DEFAULT_FILE_NAME_PATTERN: &str = "Snipaste_$yyyy-MM-dd_HH-mm-ss$";

/// Expands a file-name pattern.
pub fn expand(pattern: &str, ctx: &PatternContext<'_>) -> String {
    let mut out = String::with_capacity(pattern.len() + 16);
    let mut rest = pattern;
    while let Some(c) = rest.chars().next() {
        match c {
            '$' => match rest[1..].find('$') {
                Some(end) => {
                    out.push_str(&format_datetime(&rest[1..1 + end], ctx));
                    rest = &rest[end + 2..];
                }
                None => {
                    out.push('$');
                    rest = &rest[1..];
                }
            },
            '%' => match rest[1..].find('%') {
                Some(end) if end > 0 => {
                    let name = &rest[1..1 + end];
                    if name.eq_ignore_ascii_case("title") {
                        out.extend(ctx.title.chars().map(|c| if ILLEGAL.contains(&c) || c.is_control() { '_' } else { c }));
                    } else {
                        out.push_str(&(ctx.env)(name).unwrap_or_default());
                    }
                    rest = &rest[end + 2..];
                }
                _ => {
                    out.push('%');
                    rest = &rest[1..];
                }
            },
            c => {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out
}

/// Qt 6.2 `QDateTime::toString(format)` with English names.
pub fn format_datetime(fmt: &str, ctx: &PatternContext<'_>) -> String {
    let t = ctx.time;
    let twelve_hour = unquoted(fmt).contains(['A', 'a']);
    let chars: Vec<char> = fmt.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            // Quoted literal; '' inside or outside quotes is one quote.
            if chars.get(i + 1) == Some(&'\'') {
                out.push('\'');
                i += 2;
                continue;
            }
            i += 1;
            while i < chars.len() {
                if chars[i] == '\'' {
                    if chars.get(i + 1) == Some(&'\'') {
                        out.push('\'');
                        i += 2;
                        continue;
                    }
                    break;
                }
                out.push(chars[i]);
                i += 1;
            }
            i += 1;
            continue;
        }
        let run = chars[i..].iter().take_while(|&&x| x == c).count();
        let (used, text) = match c {
            'y' if run >= 4 => (4, format!("{:04}", t.year)),
            'y' if run >= 2 => (2, format!("{:02}", t.year.rem_euclid(100))),
            'M' if run >= 4 => (4, MONTHS[(t.month - 1) as usize % 12].to_string()),
            'M' if run == 3 => (3, MONTHS[(t.month - 1) as usize % 12][..3].to_string()),
            'M' => (run.min(2), if run >= 2 { format!("{:02}", t.month) } else { t.month.to_string() }),
            'd' if run >= 4 => (4, DAYS[t.weekday as usize % 7].to_string()),
            'd' if run == 3 => (3, DAYS[t.weekday as usize % 7][..3].to_string()),
            'd' => (run.min(2), if run >= 2 { format!("{:02}", t.day) } else { t.day.to_string() }),
            'H' => (run.min(2), if run >= 2 { format!("{:02}", t.hour) } else { t.hour.to_string() }),
            'h' => {
                let h = if twelve_hour { (t.hour + 11) % 12 + 1 } else { t.hour };
                (run.min(2), if run >= 2 { format!("{h:02}") } else { h.to_string() })
            }
            'm' => (run.min(2), if run >= 2 { format!("{:02}", t.minute) } else { t.minute.to_string() }),
            's' => (run.min(2), if run >= 2 { format!("{:02}", t.second) } else { t.second.to_string() }),
            'z' if run >= 3 => (3, format!("{:03}", t.millisecond)),
            'z' => (1, t.millisecond.to_string()),
            'A' | 'a' => {
                let pm = t.hour >= 12;
                let used = if chars.get(i + 1).is_some_and(|n| n.eq_ignore_ascii_case(&'p')) { 2 } else { 1 };
                let s = match (c == 'A', pm) {
                    (true, false) => "AM",
                    (true, true) => "PM",
                    (false, false) => "am",
                    (false, true) => "pm",
                };
                (used, s.to_string())
            }
            't' => (1, ctx.time_zone.to_string()),
            c => (1, c.to_string()),
        };
        out.push_str(&text);
        i += used;
    }
    out
}

/// The format with its quoted literals removed.
fn unquoted(fmt: &str) -> String {
    let mut out = String::new();
    let mut quoted = false;
    for c in fmt.chars() {
        if c == '\'' {
            quoted = !quoted;
        } else if !quoted {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx<'a>(title: &'a str, env: &'a dyn Fn(&str) -> Option<String>) -> PatternContext<'a> {
        PatternContext {
            time: LocalTime { year: 2026, month: 12, day: 5, weekday: 5, hour: 9, minute: 35, second: 49, millisecond: 68 },
            time_zone: "CET",
            title,
            env,
        }
    }

    fn env(name: &str) -> Option<String> {
        match name.to_ascii_uppercase().as_str() {
            "OS" => Some("Windows_NT".into()),
            "COMPUTERNAME" => Some("LAPTOP".into()),
            _ => None,
        }
    }

    #[test]
    fn observed_reference_outputs() {
        let c = ctx("", &env);
        // Values observed through sp-oracle, re-timed to the context above.
        assert_eq!(expand("t1_$yyyy-MM-dd_HH-mm-ss-zzz$", &c), "t1_2026-12-05_09-35-49-068");
        assert_eq!(
            expand("t2_$yy-M-d_H-m-s-z_MMMM_MMM_dddd_ddd_ap_AP$", &c),
            "t2_26-12-5_9-35-49-68_December_Dec_Saturday_Sat_am_AM"
        );
        assert_eq!(expand("t3_[%title%]_[%nonexistent_var%]_[%OS%]", &c), "t3_[]_[]_[Windows_NT]");
        assert_eq!(expand(DEFAULT_FILE_NAME_PATTERN, &c), "Snipaste_2026-12-05_09-35-49");
    }

    #[test]
    fn literals_and_titles() {
        let c = ctx("a:b|c", &env);
        assert_eq!(expand("$'at' hh 'o''clock' AP$", &c), "at 09 o'clock AM");
        assert_eq!(expand("%title%-%computername%", &c), "a_b_c-LAPTOP");
        assert_eq!(expand("100% $unclosed", &c), "100% $unclosed");
        assert_eq!(expand("$yyyyy$", &c), "2026y");
        assert_eq!(expand("$'at' hh:mm$", &c), "at 09:35");
        let pm = PatternContext { time: LocalTime { hour: 21, ..c.time }, ..ctx("", &env) };
        assert_eq!(format_datetime("h:mm ap / HH", &pm), "9:35 pm / 21");
    }
}
