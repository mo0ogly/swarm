//! `swarm-rust swl` through the real binary: content, refusals, no effect.
use serde_json::Value;
use std::process::{Command, Output};

fn swl(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_swarm-rust")).arg("swl").args(args).output().unwrap()
}
fn text(raw: &[u8]) -> String {
    String::from_utf8(raw.to_vec()).unwrap()
}

#[test]
fn list_show_and_check_describe_the_same_embedded_catalogue() {
    let list = swl(&["list", "--json"]);
    assert!(list.status.success(), "{}", text(&list.stderr));
    let list: Value = serde_json::from_slice(&list.stdout).unwrap();
    let modules = list["modules"].as_array().unwrap();
    assert!(modules.iter().any(|m| m["id"] == "SWL_GW_HORS_PROJET"));
    for m in modules {
        let show = swl(&["show", m["id"].as_str().unwrap(), "--json"]);
        let show: Value = serde_json::from_slice(&show.stdout).unwrap();
        assert_eq!(&show["module"], m);
        assert_eq!(show["catalogue_sha256"], list["catalogue_sha256"]);
    }
    let check: Value = serde_json::from_slice(&swl(&["check", "--json"]).stdout).unwrap();
    let total: u64 = ["candidate", "attached", "replayed"].iter().map(|k| check[k].as_u64().unwrap()).sum();
    assert_eq!(total as usize, modules.len());
    // The command never lets a declaration pass for a test result.
    assert_eq!(check["recipes"], "not_run");
}

#[test]
fn an_unfinished_campaign_shows_no_result_in_either_language() {
    let fr = text(&swl(&["show", "SWL_P002_SECOND_ENVOI", "--lang", "fr"]).stdout);
    assert!(fr.contains("campagne non finie, aucun résultat à citer"), "{fr}");
    assert!(fr.contains("Réglage: aucun\n") && fr.contains("Recette: aucune\n"), "{fr}");
    let en = text(&swl(&["show", "SWL_P002_SECOND_ENVOI", "--lang", "en"]).stdout);
    assert!(en.contains("campaign unfinished, no result to quote"), "{en}");
}

#[test]
fn unknown_module_and_unused_options_are_refused_without_output() {
    let unknown = swl(&["show", "SWL_X_ABSENT", "--json"]);
    assert!(!unknown.status.success());
    assert!(text(&unknown.stderr).contains("swl-module-unknown") || text(&unknown.stdout).contains("swl-module-unknown"));
    for args in [&["enable", "SWL_GW_HORS_PROJET"][..], &["list", "--root", "/nowhere"], &["show"], &["list", "extra"], &[]] {
        let refused = swl(args);
        assert!(!refused.status.success(), "{args:?}");
        assert!(refused.stdout.is_empty(), "{args:?}: {}", text(&refused.stdout));
    }
}
