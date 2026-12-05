use super::*;

fn p(line: &str) -> Invocation {
    parse(&split_command(line)).unwrap_or_else(|e| panic!("{line}: {e}"))
}

fn snip(line: &str) -> SnipArgs {
    match p(line).command {
        Some(Command::Snip(s)) => s,
        other => panic!("{line}: {other:?}"),
    }
}

#[test]
fn documented_snip_examples() {
    assert_eq!(snip("snip").area, SnipArea::Interactive);
    assert_eq!(snip("snip --area 10 20 300 200").area, SnipArea::Area { x: 10, y: 20, width: 300, height: 200 });
    let s = snip("snip --size 640 480 --keep_aspect_ratio");
    assert_eq!(s.area, SnipArea::Size { width: 640, height: 480 });
    assert!(s.keep_aspect_ratio);
    assert_eq!(snip("snip --full -o clipboard").area, SnipArea::Full);
    assert_eq!(snip("snip --last -o clipboard").area, SnipArea::Last);
    assert_eq!(snip("snip --active-window").area, SnipArea::ActiveWindow);
    assert_eq!(snip("snip --active-screen").area, SnipArea::ActiveScreen);
    assert_eq!(snip("snip --custom").area, SnipArea::Custom);
    assert_eq!(snip("snip --delay 1.5").delay, Some(1.5));
    let s = snip("snip --shadow --active-window -o clipboard");
    assert_eq!(s.shadow, Some(true));
    assert_eq!(s.output.unwrap().actions(), vec![OutputAction::Clipboard]);
    assert_eq!(snip("snip --no-shadow").shadow, Some(false));
    assert!(snip("snip --hold -o pin").hold);
}

#[test]
fn output_order_and_exec() {
    let s = snip(r"snip -o d:\123.png;exec(d:\ocr.exe d:\123.png)");
    assert_eq!(
        s.output.unwrap().actions(),
        vec![OutputAction::File(r"d:\123.png".into()), OutputAction::Exec(r"d:\ocr.exe d:\123.png".into())]
    );
    // Written order does not matter.
    let s = snip("snip -o pin;clipboard;file-dialog;quick-save;printer;success");
    assert_eq!(
        s.output.unwrap().actions(),
        vec![
            OutputAction::FileDialog,
            OutputAction::Printer,
            OutputAction::QuickSave,
            OutputAction::Clipboard,
            OutputAction::Pin,
            OutputAction::Success
        ]
    );
    // Example 6 of the manual: quotes and ';' inside exec(...).
    let line = r#"snip -o "d:\temp\source.png";exec(cmd /c "d:\Tesseract-OCR\tesseract.exe" "d:\temp\source.png" "d:\temp\ocr_res" -c preserve_interword_spaces=1 --oem 1 --psm 1 -l eng+chi_sim && notepad "d:\temp\ocr_res.txt")"#;
    let o = snip(line).output.unwrap();
    assert_eq!(o.files, vec![r"d:\temp\source.png".to_string()]);
    assert_eq!(o.exec.len(), 1);
    assert!(o.exec[0].starts_with("cmd /c d:\\Tesseract-OCR\\tesseract.exe"));
    assert!(o.exec[0].ends_with("notepad d:\\temp\\ocr_res.txt"));
    // Flags.
    let o = snip("snip -o ocr_clipboard;no-auto-save;silent").output.unwrap();
    assert!(o.ocr_clipboard && o.no_auto_save && o.silent);
    assert_eq!(o.actions(), vec![OutputAction::OcrClipboard]);
}

#[test]
fn exec_with_semicolon_inside() {
    let o = Outputs::parse("clipboard;exec(cmd /c \"echo a; echo b\")").unwrap();
    assert_eq!(o.exec, vec!["cmd /c \"echo a; echo b\"".to_string()]);
    assert!(o.clipboard);
}

#[test]
fn paste_commands() {
    let paste = |line: &str| match p(line).command {
        Some(Command::Paste(a)) => a,
        other => panic!("{other:?}"),
    };
    assert_eq!(paste("paste").source, PasteSource::Clipboard);
    assert_eq!(paste("paste --clipboard").source, PasteSource::Clipboard);
    assert_eq!(paste(r#"paste --plain "hello world""#).source, PasteSource::Plain("hello world".into()));
    assert_eq!(paste(r#"paste --html "<b>x</b>""#).source, PasteSource::Html("<b>x</b>".into()));
    let a = paste(r"paste --files c:/pics/ a.png b.png d:\abs.png e:/other/ c.png --pos 100 200");
    assert_eq!(
        a.source,
        PasteSource::Files(vec!["c:/pics/a.png".into(), "c:/pics/b.png".into(), r"d:\abs.png".into(), "e:/other/c.png".into()])
    );
    assert_eq!(a.pos, Some((100, 200)));
}

#[test]
fn other_commands() {
    let c = |line: &str| p(line).command.unwrap();
    assert_eq!(c("create-group"), Command::CreateGroup(None));
    assert_eq!(c(r#"switch-group "My Group""#), Command::SwitchGroup(Some("My Group".into())));
    assert_eq!(c("whiteboard --color #001122 --active-screen"), Command::Whiteboard { color: Some("#001122".into()), active_screen: true });
    assert_eq!(c("external notepad c:/123.txt"), Command::External(vec!["notepad".into(), "c:/123.txt".into()]));
    assert_eq!(c("barcode-decode c:/qr.png"), Command::BarcodeDecode("c:/qr.png".into()));
    assert_eq!(c("toggle-hot-corners"), Command::HotCorners(Toggle::Toggle));
    assert_eq!(c("disable-hotkeys"), Command::Hotkeys(Toggle::Disable));
    for name in [
        "toggle-images", "show-images", "hide-images", "switch-groups", "switch-group-prev", "empty-group",
        "show-group-manager", "no-click-through", "toggle-click-through", "show-tray-menu", "show-purchase-dialog",
        "transparent-whiteboard", "pick-color", "barcode-scan", "paste-as-image", "paste-as-plain-text",
        "clear-snip-history", "open-preferences", "docs", "exit",
    ] {
        assert!(p(name).command.is_some(), "{name}");
    }
}

#[test]
fn global_options() {
    let inv = p("--config=d:/cfg/config.ini");
    assert_eq!(inv.config.as_deref(), Some("d:/cfg/config.ini"));
    assert_eq!(inv.command, None);
    let inv = p("snip --block");
    assert_eq!(inv.block, Some(Block::UntilDone));
    let inv = p("snip --block 2 -o clipboard");
    assert_eq!(inv.block, Some(Block::Seconds(2.0)));
    assert!(matches!(inv.command, Some(Command::Snip(_))));
}

#[test]
fn errors() {
    for bad in [
        "frobnicate",
        "snip --area 1 2 3",
        "snip --full --last",
        "snip --keep_aspect_ratio",
        "snip -o",
        "snip -o exec(unclosed",
        "snip --delay -1",
        "paste --files",
        "paste --plain a --html b",
        "external",
        "exit now",
    ] {
        assert!(parse(&split_command(bad)).is_err(), "{bad}");
    }
}

#[test]
fn command_splitting() {
    assert_eq!(split_command(r#"a "b c" d"#), ["a", "b c", "d"]);
    assert_eq!(split_command(r#"say """hi""""#), ["say", "\"hi\""]);
    assert_eq!(split_command("  "), Vec::<String>::new());
}
