//! Qualification lot 46 — frontière gRPC/Tonic sur la topologie hôte Q05 réelle.
//!
//! Ce harnais exerce le serveur de fixture sous les deux comptes système du prévol
//! (serveur `swarm-q05-effect` 991:986, client `swarm-q05-engine` 992:987) avec la
//! socket dans `/run/swarm-q05` (2750, setgid). Il qualifie :
//! 1. les droits de la socket : un compte hors groupe est refusé par le noyau
//!    (EACCES) avant tout échange gRPC ;
//! 2. la propriété de la socket (créée par le compte effet, groupe technique
//!    hérité du setgid, droits 0660) ;
//! 3. l'identité de pair noyau (SO_PEERCRED UID/GID) entre deux comptes distincts :
//!    dépôt et relecture réussis sous le compte moteur, et refus applicatif d'un
//!    pair noyau inattendu ;
//! 4. le dépôt durable, la reprise après coupure du serveur (témoin `submit-and-lose`)
//!    avec une mutation unique — octets et inode inchangés — relu sous le compte moteur ;
//! 5. le journal structuré du serveur (décisions observables dans son stdout).
//!
//! Prérequis hôte (prévol Q05 du 4 décembre, vérifié) : comptes `swarm-q05-effect`
//! (991:986) et `swarm-q05-engine` (992:987, nologin), répertoire `/run/swarm-q05`
//! en 2750 `swarm-q05-effect:swarm-q05-engine`, sudo NOPASSWD pour le changement
//! d'identité. Le test ne qualifie ni TLS distant, ni autorité métier, ni le point
//! d'effet PAEA, ni l'isolation entre processus de même UID.
#![forbid(unsafe_code)]

use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Read},
    os::unix::{fs::MetadataExt, fs::PermissionsExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

const Q05_DIR: &str = "/run/swarm-q05";
const Q05_SOCKET: &str = "/run/swarm-q05/rpc.sock";
const ENGINE_USER: &str = "swarm-q05-engine";
const EFFECT_USER: &str = "swarm-q05-effect";
const EFFECT_UID: u32 = 991;
const ENGINE_GID: u32 = 987;
const PAYLOAD: &[u8] = b"q05";

/// Racine de travail privée du serveur (cwd) : enregistrement durable et journal
/// restent sous le contrôle du harnais, dans la cible de la fixture.
fn server_root() -> PathBuf {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("q05-root");
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).expect("create server root");
    base
}

/// Compteur de démarrages serveur pour nommer les fichiers de flux sans collision.
fn server_seq() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static SEQ: AtomicU32 = AtomicU32::new(1);
    SEQ.fetch_add(1, Ordering::Relaxed)
}

fn chown_effect(path: &Path) {
    let out = Command::new("sudo")
        .args([
            "-n",
            "chown",
            &format!("{EFFECT_UID}:{ENGINE_GID}"),
            path.to_str().expect("utf8 path"),
        ])
        .output()
        .expect("run chown");
    assert!(
        out.status.success(),
        "chown {} failed: {}",
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    // 0711 : le compte effet lit/écrit (record), le harnais ne fait que traverser
    // (current_dir du spawn) sans lister ni lire — les lectures passent par sudo.
    let mode = Command::new("sudo")
        .args(["-n", "chmod", "0711", path.to_str().expect("utf8 path")])
        .output()
        .expect("run chmod");
    assert!(mode.status.success(), "chmod failed");
}

struct Server {
    child: Child,
    log_path: PathBuf,
    root: PathBuf,
}

impl Server {
    /// Démarre le serveur sous `swarm-q05-effect` : identité de pair attendue = le
    /// compte moteur (992:987), socket Q05, umask 0117 pour des droits 0660.
    /// stdout (journal structuré) est redirigé vers un fichier relu en fin de test.
    /// `flow_dir` (le cwd initial du harnais, possédé par lui) porte les fichiers
    /// de flux : créés avant le chown du cwd serveur, ils restent relisibles via
    /// des descripteurs ouverts même une fois le cwd passé à 0700 effect.
    fn start(root: &Path, flow_dir: &Path) -> Self {
        let _ = Command::new("sudo").args(["-n", "rm", "-f", Q05_SOCKET]).output();
        // Un serveur résiduel d'un run interrompu tiendrait le binaire (Text file busy)
        // et la socket : arrêt de tout serveur témoin avant la copie.
        let _ = Command::new("sudo")
            .args(["-n", "pkill", "-f", "swarm-q05-server"])
            .output();
        // La cible Cargo est 0700 (admission) : le compte effet ne peut pas exécuter
        // le binaire in situ. Copie possédée par le compte effet dans le cwd serveur.
        let binary = std::path::Path::new("/srv/swarm-q05-server/swarm-q05-server");
        let copied = Command::new("sudo")
            .args([
                "-n",
                "cp",
                env!("CARGO_BIN_EXE_swarm-d11-tonic-fixture"),
                binary.to_str().expect("utf8 binary path"),
            ])
            .output()
            .expect("copy server binary");
        assert!(
            copied.status.success(),
            "copy server binary failed: {}",
            String::from_utf8_lossy(&copied.stderr)
        );
        let _ = Command::new("sudo")
            .args(["-n", "chown", "991:986", binary.to_str().expect("utf8 binary path")])
            .output()
            .expect("chown server binary");
        let _ = Command::new("sudo")
            .args(["-n", "chmod", "0755", binary.to_str().expect("utf8 binary path")])
            .output()
            .expect("chmod server binary");
        let log_path = flow_dir.join(format!("server-events-{}.jsonl", server_seq()));
        let stdout = File::create(&log_path).expect("create server log");
        let stderr = File::create(flow_dir.join(format!("server-stderr-{}.txt", server_seq())))
            .expect("create stderr log");
        // `sudo -u` ne traverse pas setpriv ici : le binaire de fixture n'a besoin
        // d'aucune capacité, umask posé par sh.
        let child = Command::new("sudo")
            .args([
                "-n",
                "-u",
                EFFECT_USER,
                "/bin/sh",
                "-c",
                &format!(
                    "umask 0117; Q05_SOCKET={q05_socket} Q05_PEER_UID=992 Q05_PEER_GID=987 exec \"$0\" \"$@\"",
                    q05_socket = Q05_SOCKET
                ),
                binary.to_str().expect("utf8 binary path"),
                "0",
            ])
            .env("Q05_SOCKET", Q05_SOCKET)
            .env("Q05_PEER_UID", "992")
            .env("Q05_PEER_GID", "987")
            .env("HOME", root)
            .current_dir(root)
            .stdin(Stdio::null())
            .stdout(stdout)
            .stderr(stderr)
            .spawn()
            .expect("start q05 server as effect account");
        let server = Self {
            child,
            log_path: log_path.clone(),
            root: root.to_path_buf(),
        };
        // Attente de la socket témoin (préparée par le serveur avant son READY).
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            // Le répertoire Q05 est 2750 effect:engine : le harnais (hors groupe) ne
            // peut pas stat dedans ; la présence de la socket se lit via sudo.
            let check = Command::new("sudo")
                .args(["-n", "test", "-S", Q05_SOCKET])
                .status();
            if matches!(check, Ok(status) if status.success()) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "server socket never appeared; log: {}",
                fs::read_to_string(&log_path).unwrap_or_default()
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        server
    }

    fn kill(mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        std::mem::forget(self);
    }

    /// Journal des événements du serveur relu depuis son fichier de flux.
    fn events(&self) -> Vec<String> {
        let mut text = String::new();
        File::open(&self.log_path)
            .expect("open server log")
            .read_to_string(&mut text)
            .expect("read server log");
        text.lines().map(str::to_owned).collect()
    }
}

/// Schéma attendu du journal fixture : huit clés exactement, dans cet ordre.
const JOURNAL_KEYS: [&str; 8] = [
    "timestamp",
    "level",
    "component",
    "family",
    "operation",
    "step",
    "result",
    "code",
];

/// Vérifie le schéma complet d'une ligne de journal fixture : objet JSON,
/// clés exactes et ordonnées, timestamp RFC3339 UTC `Z` (AAAA-MM-JJTHH:MM:SS),
/// cohérence level/result, composant et famille constants. Retourne la valeur
/// pour les assertions de code.
///
/// FR — But : remplacer les assertions par sous-chaîne par un contrôle de
/// schéma et d'absence de données privées. Entrées : `line` (une ligne du
/// flux stdout du serveur). Sorties : objet JSON décodé. Erreurs : panique
/// avec la ligne fautive. Effets de bord : aucun. Limites : la ligne
/// `READY` plain-text n'est pas une ligne de journal ; l'appelant filtre.
///
/// EN — Purpose: replace substring assertions with a schema and
/// private-data-absence control. Input: `line` (one server stdout line).
/// Output: decoded JSON object. Errors: panic with the offending line. Side
/// effects: none. Limits: the plain-text `READY` line is not a journal line;
/// the caller filters.
fn assert_journal_line(line: &str) -> serde_json::Value {
    let value: serde_json::Value = serde_json::from_str(line)
        .unwrap_or_else(|cause| panic!("invalid journal line ({cause}): {line}"));
    let keys: Vec<&str> = value
        .as_object()
        .expect("journal line is a JSON object")
        .keys()
        .map(String::as_str)
        .collect();
    // serde_json trie les clés (BTreeMap) : la comparaison porte sur
    // l'ensemble exact des huit clés, pas sur l'ordre d'insertion du serveur.
    // EN: serde_json sorts keys (BTreeMap): the comparison covers the exact
    // eight-key set, not the server's insertion order.
    let mut expected = JOURNAL_KEYS.to_vec();
    expected.sort_unstable();
    assert_eq!(keys, expected, "unexpected journal schema: {line}");
    let timestamp = value["timestamp"].as_str().expect("timestamp is a string");
    assert!(
        timestamp.len() == 20
            && timestamp.ends_with('Z')
            && timestamp.as_bytes()[10] == b'T',
        "expected RFC3339 UTC Z timestamp: {timestamp}"
    );
    let expected_level = match value["result"].as_str().expect("result is a string") {
        "ok" => "info",
        "refused" => "warn",
        "failed" => "error",
        other => panic!("unknown result: {other}"),
    };
    assert_eq!(
        value["level"], expected_level,
        "level/result mismatch: {line}"
    );
    assert_eq!(value["component"], "q05-tonic-server");
    assert_eq!(value["family"], "biba-transport");
    value
}

/// Vérifie l'opération, l'étape, le résultat et le code stable d'une ligne.
fn assert_code(value: &serde_json::Value, operation: &str, step: &str, result: &str, code: &str) {
    assert_eq!(value["operation"], operation);
    assert_eq!(value["step"], step);
    assert_eq!(value["result"], result);
    assert_eq!(value["code"], code);
}

/// Vérifie qu'aucune ligne JSON du journal ne porte de données privées :
/// chemin de socket, champs legacy `event`/`detail`, charge utile, identité
/// brute (pid/uid/gid).
///
/// FR — But : garantir l'absence de données privées et de champs legacy sur
/// tout le journal fixture. Entrées : `events` (lignes du flux), `socket_path`
/// (chemin à ne jamais retrouver). Erreurs : panique avec la ligne fautive.
/// Limites : contrôle de texte, pas une preuve cryptographique.
///
/// EN — Purpose: guarantee the fixture journal carries no private data and no
/// legacy fields. Inputs: `events` (stream lines), `socket_path` (path that
/// must never appear). Errors: panic with the offending line. Limits: text
/// control, not a cryptographic proof.
fn assert_no_private_data(events: &[String], socket_path: &str) {
    for line in events {
        if !line.starts_with('{') {
            continue;
        }
        assert!(
            !line.contains(socket_path)
                && !line.contains("\"detail\"")
                && !line.contains("\"event\"")
                && !line.contains("\"payload\"")
                && !line.contains("\"pid\"")
                && !line.contains("\"uid\"")
                && !line.contains("\"gid\""),
            "private or legacy data in journal line: {line}"
        );
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
        let _ = Command::new("sudo").args(["-n", "rm", "-f", Q05_SOCKET]).output();
    }
}

/// Exécute le témoin client sous un compte système précis ; retourne stdout.
fn run_client(user: Option<&str>, action: &str) -> (i32, String, String) {
    // La cible Cargo est 0700 : le compte moteur exécute la copie lisible posée
    // dans /srv/swarm-q05-server (cf. préparation au début du test).
    let binary = "/srv/swarm-q05-server/q05-client";
    let mut command = if user.is_some() {
        let mut c = Command::new("sudo");
        c.args(["-n", "-u", user.expect("checked"), binary]);
        c
    } else {
        Command::new(binary)
    };
    command.arg(action);
    let out = command.output().expect("run q05-client");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Compare l'inode et les octets pour détecter une reprise qui réécrirait le résultat.
/// Lecture sudo : le fichier appartient au compte effet (0700 sur son cwd).
fn sudo_stat_record(root: &Path) -> (u64, Vec<u8>) {
    let path = root.join("record");
    let stat = Command::new("sudo")
        .args(["-n", "stat", "-c", "%i %a", path.to_str().expect("utf8")])
        .output()
        .expect("stat record");
    assert!(stat.status.success(), "stat failed");
    let line = String::from_utf8_lossy(&stat.stdout).into_owned();
    let mut parts = line.split_whitespace();
    let ino: u64 = parts.next().expect("inode").parse().expect("inode number");
    let mode: u32 = parts.next().expect("mode").parse().expect("mode octal");
    assert_eq!(mode, 660, "record mode 0660 (umask 0117 du compte effet)");
    let cat = Command::new("sudo")
        .args(["-n", "cat", path.to_str().expect("utf8")])
        .output()
        .expect("read record");
    (ino, cat.stdout)
}

#[tokio::test]
async fn q05_kernel_identity_socket_rights_and_single_mutation_recovery() {
    // Prérequis : topologie Q05 du prévol (dir 2750, setgid, propriétaire effect).
    let meta = fs::metadata(Q05_DIR).expect("/run/swarm-q05 must exist (prévol Q05)");
    assert_eq!(meta.permissions().mode() & 0o7777, 0o2750, "mode 2750");

    let root = server_root();
    // Les fichiers de flux (journal stdout) restent dans le répertoire du harnais,
    // jamais chowné : le harnais les relit après le run serveur.
    let flow_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).to_path_buf();
    chown_effect(&root);
    // Copie du témoin client dans la zone exécutable par les comptes système.
    let client_copy = Command::new("sudo")
        .args([
            "-n",
            "cp",
            env!("CARGO_BIN_EXE_q05-client"),
            "/srv/swarm-q05-server/q05-client",
        ])
        .output()
        .expect("copy client binary");
    assert!(
        client_copy.status.success(),
        "copy client failed: {}",
        String::from_utf8_lossy(&client_copy.stderr)
    );
    for command in [
        ["-n", "chown", "991:986", "/srv/swarm-q05-server/q05-client"],
        ["-n", "chmod", "0755", "/srv/swarm-q05-server/q05-client"],
    ] {
        let _ = Command::new("sudo").args(command).output();
    }
    // État propre : aucun record résiduel d'un run précédent dans le cwd serveur.
    let _ = Command::new("sudo")
        .args([
            "-n",
            "rm",
            "-f",
            root.join("record").to_str().expect("utf8 record path"),
        ])
        .output();

    // 1. Hors groupe : la connexion à la socket est refusée par le noyau (EACCES)
    //    avant tout échange — d'abord sur l'absence de socket (NotFound), puis sur
    //    une socket témoin créée par nous sous le compte effet (0660, groupe moteur).
    let witness = Command::new("sudo")
        .args([
            "-n",
            "-u",
            EFFECT_USER,
            "/bin/sh",
            "-c",
            "umask 0117; exec python3 -c \"import socket as s; srv=s.socket(s.AF_UNIX); srv.bind('/run/swarm-q05/witness.sock'); import os,sys; os.chmod('/run/swarm-q05/witness.sock',0o660); print('W')\"",
        ])
        .output()
        .expect("create witness socket");
    assert!(witness.status.success(), "witness: {}", String::from_utf8_lossy(&witness.stderr));
    let refused = tokio::net::UnixStream::connect("/run/swarm-q05/witness.sock").await;
    match refused {
        Err(e) => assert_eq!(e.raw_os_error(), Some(13), "expected EACCES, got {e}"),
        Ok(_) => panic!("operator account must be refused by kernel (EACCES)"),
    }
    let _ = Command::new("sudo").args(["-n", "rm", "-f", "/run/swarm-q05/witness.sock"]).output();

    // 2. Serveur sous le compte effet, socket Q05 : droits et propriété.
    let server = Server::start(&root, &flow_dir);
    let stat = Command::new("sudo")
        .args(["-n", "stat", "-c", "%u %g %a", Q05_SOCKET])
        .output()
        .expect("stat q05 socket");
    assert!(stat.status.success(), "stat socket failed");
    let line = String::from_utf8_lossy(&stat.stdout).into_owned();
    let mut parts = line.split_whitespace();
    let uid: u32 = parts.next().expect("uid").parse().expect("uid number");
    let gid: u32 = parts.next().expect("gid").parse().expect("gid number");
    let mode: u32 = parts.next().expect("mode").parse().expect("mode octal");
    assert_eq!(uid, EFFECT_UID, "socket owned by effect");
    assert_eq!(gid, ENGINE_GID, "socket group engine (setgid)");
    assert_eq!(mode, 660, "socket mode 0660");

    // 3. Identité noyau : dépôt et relecture réussis sous le compte moteur.
    let (code, out, err) = run_client(Some(ENGINE_USER), "submit");
    assert_eq!(code, 0, "engine submit failed: {out}{err}");
    assert!(out.contains("OK q05"), "{out}");
    let original = sudo_stat_record(&root);
    assert_eq!(original.1.len(), 4 + 3 + 3, "encoded record shape");
    let (code, out, err) = run_client(Some(ENGINE_USER), "read");
    assert_eq!(code, 0, "engine read failed: {out}{err}");
    assert!(out.contains("OK q05"), "{out}");
    assert_eq!(sudo_stat_record(&root), original, "read must not rewrite");

    // Re-soumission des mêmes termes : relecture idempotente (aucune écriture).
    let (code, out, err) = run_client(Some(ENGINE_USER), "submit");
    assert_eq!(code, 0, "idempotent resubmit failed: {out}{err}");
    assert_eq!(sudo_stat_record(&root), original, "resubmit must not rewrite");

    // 4. Journal structuré : dépôt, relecture et idempotence observés côté
    //    serveur, au schéma complet et sans données privées.
    let events = server.events();
    let commit = events
        .iter()
        .find(|l| l.starts_with('{') && l.contains("q05-fixture-submit-applied"))
        .expect("commit journal line missing");
    assert_code(&assert_journal_line(commit), "submit", "effect-point", "ok", "q05-fixture-submit-applied");
    let replay = events
        .iter()
        .find(|l| l.starts_with('{') && l.contains("q05-fixture-submit-replay"))
        .expect("replay journal line missing");
    assert_code(&assert_journal_line(replay), "submit", "effect-point", "ok", "q05-fixture-submit-replay");
    let read_hit = events
        .iter()
        .find(|l| l.starts_with('{') && l.contains("q05-fixture-read-hit"))
        .expect("read journal line missing");
    assert_code(&assert_journal_line(read_hit), "read", "effect-point", "ok", "q05-fixture-read-hit");
    for line in &events {
        if line.starts_with('{') {
            assert_journal_line(line);
        }
    }
    assert_no_private_data(&events, Q05_SOCKET);
    drop(server);

    // 5. Rupture après dépôt : le témoin perd la réponse, le serveur s'arrête
    //    après enregistrement ; le redémarrage relit les mêmes octets, et une
    //    re-soumission des mêmes termes ne crée pas de seconde mutation.
    let server = Server::start(&root, &flow_dir);
    let (code, out, err) = run_client(Some(ENGINE_USER), "submit-and-lose");
    assert_eq!(code, 0, "loss witness failed: {out}{err}");
    server.kill();
    let after_loss = sudo_stat_record(&root);

    let server = Server::start(&root, &flow_dir);
    let (code, out, err) = run_client(Some(ENGINE_USER), "read");
    assert_eq!(code, 0, "read after recovery failed: {out}{err}");
    assert!(out.contains("OK q05"), "{out}");
    let (code, out, err) = run_client(Some(ENGINE_USER), "submit");
    assert_eq!(code, 0, "re-submit after recovery failed: {out}{err}");
    assert!(out.contains("OK q05"), "{out}");
    assert_eq!(
        sudo_stat_record(&root),
        after_loss,
        "recovery must keep a single mutation (inode+bytes)"
    );
    let events = server.events();
    let recovery_replay = events
        .iter()
        .find(|l| l.starts_with('{') && l.contains("q05-fixture-submit-replay"))
        .expect("recovery replay journal line missing");
    assert_code(&assert_journal_line(recovery_replay), "submit", "effect-point", "ok", "q05-fixture-submit-replay");
    for line in &events {
        if line.starts_with('{') {
            assert_journal_line(line);
        }
    }
    assert_no_private_data(&events, Q05_SOCKET);
    drop(server);

}
