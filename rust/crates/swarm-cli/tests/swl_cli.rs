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
    // A scenario only declared says so, and never reads as unfinished or measured.
    let listed = text(&swl(&["show", "SWL_D01_ORIGINE", "--lang", "en"]).stdout);
    assert!(listed.contains("declared; read any result in Swarm-Lite") && listed.contains("undecided / candidate"), "{listed}");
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

/// Every option the command does not use is refused by its presence, even when
/// its value equals the default. `--json` and `--lang` stay accepted, once.
#[test]
fn unused_options_are_refused_even_with_their_default_value() {
    assert!(swl(&["check", "--json", "--lang", "en"]).status.success());
    for args in [&["check", "--root", "."][..], &["check", "--phase", "delivery"], &["check", "--input", ""], &["check", "--output", ""],
        &["check", "--task", ""], &["check", "--json", "--json"]] {
        let refused = swl(args);
        assert!(!refused.status.success(), "{args:?} accepted");
        assert!(refused.stdout.is_empty(), "{args:?}: {}", text(&refused.stdout));
    }
}

/// Run from an initialized Root whose saved temporary directory is missing:
/// `swl` must not create it, nor read a broken settings file. The control is
/// `version`, which does apply that setting in the same Root.
#[cfg(target_os = "linux")]
#[test]
fn swl_leaves_the_current_root_untouched() {
    use swarm_engine::{RootStore, SystemEnvironment};
    let root = tempfile::tempdir_in(swarm_engine::fixture_area()).unwrap();
    let store = RootStore::initialize(root.path(), &mut SystemEnvironment).unwrap();
    let temporary = store.settings().unwrap().values.runtime_temporary_path(root.path()).unwrap();
    store.close().unwrap();
    assert!(temporary.starts_with(root.path()), "the fixture must own {}", temporary.display());
    let run = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_swarm-rust")).args(args).current_dir(root.path()).output().unwrap();
    if temporary.exists() {
        std::fs::remove_dir(&temporary).unwrap();
    }
    for args in [&["swl", "list"][..], &["swl", "check", "--json"], &["swl", "show", "SWL_X_ABSENT"], &["swl", "enable"],
        &["swl", "--help"], &["swl", "-h"], &["swl", "list", "--help"], &["swl", "--help", "--root", "."], &["swl", "--root", ".", "-h"]] {
        run(args);
        assert!(!temporary.exists(), "{args:?} created the temporary directory");
    }
    run(&["version", "--json"]);
    assert!(temporary.is_dir(), "control: another command applies the setting");
    std::fs::write(root.path().join(".swarm/engine-settings.json"), b"{").unwrap();
    assert!(!run(&["version", "--json"]).status.success(), "control: a broken setting refuses another command");
    for args in [&["swl", "check"][..], &["swl", "--help"], &["swl", "-h"]] {
        assert!(run(args).status.success(), "{args:?} depends on the Root settings");
    }
}

/// Help describes `swl` itself, in both languages, and hides no refused option
/// whatever the order of the arguments.
#[test]
fn help_is_specific_and_still_refuses_unused_options() {
    for (args, words) in [(&["--help", "--lang", "fr"][..], "aucune recette"), (&["-h", "--lang", "en"], "no recipe"),
        (&["list", "--help", "--lang", "fr"], "aucune recette")] {
        let help = swl(args);
        assert!(help.status.success(), "{args:?}: {}", text(&help.stderr));
        let shown = text(&help.stdout);
        assert!(shown.contains("swl show ID") && shown.contains(words), "{args:?}: {shown}");
        assert!(!shown.contains("lifecycle list"), "{args:?} shows the general help");
    }
    for args in [&["--help", "--root", "."][..], &["--root", ".", "--help"], &["-h", "--phase", "delivery"], &["--help", "--help"]] {
        let refused = swl(args);
        assert!(!refused.status.success(), "{args:?} accepted");
        assert!(refused.stdout.is_empty(), "{args:?}: {}", text(&refused.stdout));
    }
}
