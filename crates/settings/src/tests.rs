use super::*;

/// Same constructs as a real reference config.ini (values made up).
const SAMPLE: &str = "[General]\r\nstartup_fix=2\r\nfirst_run=false\r\nlast_save_folder=D:/Some Folder/out\r\nlanguage=en\r\n\r\n\
[Misc]\r\npreload_dlls_last_interval=30\r\n\r\n\
[Hotkey]\r\nsnip=\"201326657, 201326657\"\r\n\r\n\
[Interface]\r\ntray_color=@Variant(\\0\\0\\0\\x43\\x1\\0\\0\\xff\\xff\\xff\\xff\\xff\\xff\\0\\0)\r\n\r\n\
[Snip]\r\nask_for_confirm_on_esc=false\r\ncrashes=python.exe, code.exe, wemeetapp.exe\r\n\r\n\
[Output]\r\nimage_quality=100\r\n";

#[test]
fn reads_reference_constructs() {
    let s = Settings::from_bytes(SAMPLE.as_bytes());
    assert_eq!(s.int("startup_fix", 0), 2);
    assert!(!s.bool("first_run", true));
    assert_eq!(s.string("last_save_folder", ""), "D:/Some Folder/out");
    assert_eq!(s.string("language", ""), "en");
    let keys = s.hotkeys("Hotkey/snip").unwrap();
    assert_eq!(keys.len(), 2);
    assert_eq!(keys[0].to_string(), "Ctrl+Alt+A");
    assert_eq!(s.value("Interface/tray_color"), Some(Value::Variant(Variant::Color(Some(Rgba::rgba(255, 255, 255, 0))))));
    assert_eq!(s.list("Snip/crashes"), ["python.exe", "code.exe", "wemeetapp.exe"]);
    assert_eq!(s.int("Output/image_quality", -1), 100);
    assert_eq!(s.int("Output/missing", -1), -1);
}

#[test]
fn round_trips_byte_for_byte() {
    let s = Settings::from_bytes(SAMPLE.as_bytes());
    assert_eq!(String::from_utf8(s.document().to_bytes(true)).unwrap(), SAMPLE);
}

#[test]
fn writes_like_qsettings() {
    let mut s = Settings::in_memory();
    s.set_string("Snip/text", "a, b; c");
    s.set_string("Snip/padded", " x ");
    s.set_string("Snip/escapes", "tab\there \"q\" back\\slash\u{1}9");
    s.set_string("Snip/unicode", "截图");
    s.set_string("Snip/at", "@home");
    s.set_bool("General/real_general_group", true);
    s.set_bool("top_level", true);
    s.set_pair(Value::List(vec!["a.exe".into(), "b c.exe".into()]).pipe("Snip/list"));
    s.set_color("Interface/tray_color", Rgba::rgba(255, 255, 255, 0));
    s.set_string("Snip/sub/key", "v");
    s.set_string("Snip/weird key%", "v");
    let text = String::from_utf8(s.document().to_bytes(false)).unwrap();
    assert!(text.contains("text=\"a, b; c\"\n"), "{text}");
    assert!(text.contains("padded=\" x \"\n"));
    assert!(text.contains("escapes=tab\\there \\\"q\\\" back\\\\slash\\x1\\x39\n"), "{text}");
    assert!(text.contains("unicode=截图\n"));
    assert!(text.contains("at=@@home\n"));
    assert!(text.contains("[%General]\nreal_general_group=true\n"));
    assert!(text.contains("[General]\ntop_level=true\n"));
    assert!(text.contains("list=a.exe, b c.exe\n"));
    assert!(text.contains("tray_color=@Variant(\\0\\0\\0\\x43\\x1\\0\\0\\xff\\xff\\xff\\xff\\xff\\xff\\0\\0)\n"), "{text}");
    assert!(text.contains("sub\\key=v\n"));
    assert!(text.contains("weird%20key%25=v\n"));
    // And everything reads back.
    let r = Settings::from_bytes(text.as_bytes());
    for key in s.document().keys() {
        assert_eq!(r.value(&key), s.value(&key), "{key}");
    }
    assert_eq!(r.string("Snip/escapes", ""), "tab\there \"q\" back\\slash\u{1}9");
    assert_eq!(r.string("Snip/at", ""), "@home");
}

#[test]
fn comments_continuations_and_quirks() {
    let text = "; leading comment\n[Snip]\nkey=value ; trailing comment\nquoted=\"a;b\" ; c\nmulti=one\\\ntwo\nempty=\n\n[general]\nlower=1\n";
    let s = Settings::from_bytes(text.as_bytes());
    assert_eq!(s.string("Snip/key", ""), "value");
    assert_eq!(s.string("Snip/quoted", ""), "a;b");
    assert_eq!(s.string("Snip/multi", ""), "onetwo");
    assert!(s.contains("Snip/empty"));
    assert_eq!(s.int("lower", 0), 1);
    assert!(s.bool("Snip/missing", true));
}

#[test]
fn save_and_reload() {
    let dir = std::env::temp_dir().join(format!("sp-settings-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.ini");
    let mut s = Settings::load(&path).unwrap();
    assert!(!s.contains("Output/image_quality"));
    s.set_int("Output/image_quality", 90);
    s.set_float("Paste/opacity", 0.5);
    s.save().unwrap();
    let r = Settings::load(&path).unwrap();
    assert_eq!(r.int("Output/image_quality", -1), 90);
    assert_eq!(r.float("Paste/opacity", 0.0), 0.5);
    std::fs::remove_dir_all(&dir).unwrap();
}

trait Pipe {
    fn pipe(self, key: &str) -> (String, Value);
}

impl Pipe for Value {
    fn pipe(self, key: &str) -> (String, Value) {
        (key.to_string(), self)
    }
}

impl Settings {
    fn set_pair(&mut self, (k, v): (String, Value)) {
        self.set(&k, v);
    }
}

