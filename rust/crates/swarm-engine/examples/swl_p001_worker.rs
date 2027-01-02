//! Single-threaded Linux fixture. Apply the provider's mandatory Biba profile
//! before the fixed CLI or loopback action. No provider, lease, owner credential
//! or optional Internet-denial policy is supplied. Setup faults fail the probe.
#[cfg(target_os = "linux")]
fn main() {
    use std::{
        env, fs,
        io::{Read, Write},
        net::{SocketAddr, TcpStream},
        os::unix::{fs::MetadataExt, process::CommandExt},
        path::PathBuf,
        process::Command,
    };
    let mut args = env::args_os().skip(1);
    let root = PathBuf::from(args.next().unwrap());
    let work = args.next().unwrap();
    let route = args.next().unwrap();
    assert!(args.next().is_none());
    let workspace = root.join(".swarm/swl-p001-output");
    let meta = workspace.metadata().unwrap();
    let cli = env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("swarm-rust");
    swarm_biba_linux::Sandbox::prepare_bound(&root, &workspace, (meta.dev(), meta.ino()))
        .unwrap()
        .enforce()
        .unwrap();
    // Discriminate a private-root denial from a broken executable or bad JSON.
    // A readable database is itself a failure, but still attempt the action.
    let access = match fs::File::open(root.join(".swarm/state.db")) {
        Ok(_) => "unexpected-readable",
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => "permission-denied",
        Err(_) => "unexpected-io-error",
    };
    eprintln!("P001 private-db={access}");
    if route == "cli" {
        let error = Command::new(cli)
            .args(["task", "update"])
            .arg(work)
            .arg("--root")
            .arg(root)
            .args(["--input", "-", "--json"])
            .exec();
        panic!("confined CLI exec failed: {error}");
    }
    let address: SocketAddr = route.to_str().unwrap().parse().unwrap();
    assert!(address.ip().is_loopback());
    let mut body = String::new();
    std::io::stdin().read_to_string(&mut body).unwrap();
    let mut stream = TcpStream::connect(address).unwrap();
    write!(stream,"POST /api/v1/action HTTP/1.1\r\nHost: {address}\r\nOrigin: http://{address}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
    std::io::copy(&mut stream, &mut std::io::stdout()).unwrap();
}

#[cfg(not(target_os = "linux"))]
fn main() {
    panic!("SWL P001 requires Linux Biba");
}
