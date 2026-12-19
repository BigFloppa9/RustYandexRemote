use stationbot_luna::{assets::Assets, modmeta::{parse, parse_words, CfgKind}, modules::Modules};
use std::sync::Arc;

#[test]
fn test_parse_meta_and_cfg() {
    let src = r#"#!/bin/sh
# meta name: Router
# meta version: 1.0.0
# meta words: reboot router
# cfg IP | text | 192.168.0.1 | Router IP
# cfg TEST | bool | no | Dry run
echo ok
"#;
    let meta = parse(src);
    assert_eq!(meta.name, "Router");
    assert_eq!(meta.version, "1.0.0");
    assert!(meta.words.contains(&"reboot router".to_string()));
    assert_eq!(meta.cfg.len(), 2);
    assert_eq!(meta.cfg[0].key, "IP");
    assert_eq!(meta.cfg[0].kind, CfgKind::Text);
    assert_eq!(meta.cfg[1].kind, CfgKind::Bool);
}

#[test]
fn test_parse_words() {
    assert_eq!(parse_words("A, B"), vec!["a".to_string(), "b".to_string()]);
}

#[test]
fn test_install_preserves_voice_and_cfg() {
    let tmp = tempfile::tempdir().unwrap();
    let assets = Arc::new(Assets::new(tmp.path()).unwrap());
    let mods = Modules::new(assets);
    let src1 = r#"#!/bin/sh
# meta name: Demo
# meta words: hello
# cfg IP | text | 1.1.1.1 | ip
echo 1
"#;
    let installed1 = mods.install_from_upload("st1", "demo.sh", src1, None).unwrap();
    let action = mods.get("st1", &installed1.id).unwrap().unwrap();
    mods.set_voice("st1", &action.id, "custom, phrase").unwrap();
    mods.cfg_set("st1", &action.id, 0, "9.9.9.9").unwrap();
    mods.set_enabled("st1", &action.id, true).unwrap();
    let src2 = src1.replace("hello", "ignored");
    let installed2 = mods.install_from_upload("st1", "demo.sh", &src2, None).unwrap();
    let action2 = mods.get("st1", &installed2.id).unwrap().unwrap();
    assert_eq!(action2.voice, vec!["custom", "phrase"]);
    assert_eq!(action2.cfg[0].value.as_deref(), Some("9.9.9.9"));
    assert!(action2.enabled);
}

#[test]
fn test_run_source_exports_cfg() {
    let tmp = tempfile::tempdir().unwrap();
    let assets = Arc::new(Assets::new(tmp.path()).unwrap());
    let mods = Modules::new(assets);
    let src = r#"#!/bin/sh
# meta name: X
# cfg PORT | int | 80 | port
echo ok
"#;
    mods.install_from_upload("st1", "x.sh", src, None).unwrap();
    let cmd = mods.run_source("st1", "x.sh").unwrap();
    assert!(cmd.contains("CFG_PORT="));
}


#[test]
fn test_run_permission_defaults_off_toggles_and_survives_reupload() {
    let tmp = tempfile::tempdir().unwrap();
    let mods = Modules::new(Arc::new(Assets::new(tmp.path()).unwrap()));
    let src = "#!/bin/sh\n# meta name: Demo\necho 1\n";
    let id = mods.install_from_upload("st1", "demo.sh", src, None).unwrap().id;
    let a = mods.get("st1", &id).unwrap().unwrap();
    assert!(!a.run_viewer && !a.run_operator);
    mods.toggle_run("st1", &id, "operator").unwrap();
    mods.install_from_upload("st1", "demo.sh", src, None).unwrap();
    let a = mods.get("st1", &id).unwrap().unwrap();
    assert!(a.run_operator && !a.run_viewer);
    assert_eq!(a.to_public()["run_operator"], true);
    mods.toggle_run("st1", &id, "operator").unwrap();
    assert!(!mods.get("st1", &id).unwrap().unwrap().run_operator);
    assert!(mods.toggle_run("st1", &id, "owner").is_err());
}

