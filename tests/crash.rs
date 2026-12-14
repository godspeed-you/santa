//! Real process crashes (abort) at publication stages, then restart and
//! verify convergence (G09/G16). Requires the fault-injection build.

mod common;

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::*;

const BIN: &str = env!("CARGO_BIN_EXE_santa");

struct Guard(std::process::Child);
impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn run(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(BIN).args(args).output().unwrap();
    (
        o.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&o.stdout).into(),
        String::from_utf8_lossy(&o.stderr).into(),
    )
}

fn start(env: &Env, fault: Option<&str>) -> std::process::Child {
    let cfg = env.root().join("manage.toml");
    std::fs::write(&cfg, config_text(env.root(), "")).unwrap();
    let mut c = Command::new(BIN);
    c.args(["manage", "--config", cfg.to_str().unwrap()])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(f) = fault {
        c.env("SANTA_FAULT", f).env("SANTA_FAULT_MODE", "abort");
    }
    let child = c.spawn().unwrap();
    let sock = env.cfg.paths.socket.display().to_string();
    let t = Instant::now();
    while run(&["--socket", &sock, "status"]).0 != 0 {
        assert!(t.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(100));
    }
    child
}

fn j(env: &Env, args: &[&str]) -> serde_json::Value {
    let sock = env.cfg.paths.socket.display().to_string();
    let mut a = vec!["--socket", sock.as_str(), "--json"];
    a.extend_from_slice(args);
    let (code, out, err) = run(&a);
    assert_eq!(code, 0, "{args:?}: {err}");
    serde_json::from_str(&out).unwrap()
}

fn prepare(env: &Env) -> (String, String) {
    j(
        env,
        &[
            "repo",
            "create",
            "deb",
            "--type",
            "apt",
            "--signing-key",
            &env.key,
        ],
    );
    j(env, &["channel", "create", "deb", "stable"]);
    let a = j(
        env,
        &[
            "artifact",
            "import",
            "--format",
            "deb",
            fixture("deb/santa-hello_1.0-1_amd64.deb").to_str().unwrap(),
        ],
    )["sha256"]
        .as_str()
        .unwrap()
        .to_string();
    j(
        env,
        &["draft", "add", "deb", "stable", "--component", "main", &a],
    );
    let s1 = j(env, &["snapshot", "create", "deb", "stable"])["id"]
        .as_str()
        .unwrap()
        .to_string();
    j(env, &["publish", "deb", "stable", "--snapshot", &s1]);
    let b = j(
        env,
        &[
            "artifact",
            "import",
            "--format",
            "deb",
            fixture("deb/santa-hello_1.1-1_amd64.deb").to_str().unwrap(),
        ],
    )["sha256"]
        .as_str()
        .unwrap()
        .to_string();
    j(
        env,
        &["draft", "add", "deb", "stable", "--component", "main", &b],
    );
    let s2 = j(env, &["snapshot", "create", "deb", "stable"])["id"]
        .as_str()
        .unwrap()
        .to_string();
    (s1, s2)
}

fn crash_at(point: &str) -> (Env, String, String, serde_json::Value, Guard) {
    let env = env();
    let mut m = start(&env, None);
    let (s1, s2) = prepare(&env);
    let _ = m.kill();
    let _ = m.wait();
    let mut m = start(&env, Some(point));
    let sock = env.cfg.paths.socket.display().to_string();
    let (code, _, _) = run(&[
        "--socket",
        &sock,
        "publish",
        "deb",
        "stable",
        "--snapshot",
        &s2,
        "--idempotency-key",
        "crash-test",
    ]);
    assert_eq!(code, 5, "the client sees the service disappear");
    let st = m.wait().unwrap();
    assert!(!st.success(), "manage must have aborted at {point}");
    let g = Guard(start(&env, None));
    let ch = j(&env, &["channel", "show", "deb", "stable"]);
    // Retrying with the same idempotency key returns the recorded operation.
    let retry = j(
        &env,
        &[
            "publish",
            "deb",
            "stable",
            "--snapshot",
            &s2,
            "--idempotency-key",
            "crash-test",
        ],
    );
    (
        env,
        s1,
        s2,
        serde_json::json!({"channel": ch, "retry": retry}),
        g,
    )
}

#[test]
fn crash_before_pointer_switch_keeps_old_publication() {
    let (env, s1, _s2, v, _g) = crash_at("publish.before_switch");
    assert_eq!(v["channel"]["current_publication"]["snapshot"], s1.as_str());
    assert_eq!(v["retry"]["operation"]["state"], "interrupted");
    assert!(
        std::fs::read_dir(env.published().join(".staging"))
            .unwrap()
            .next()
            .is_none()
    );
    let audit = j(&env, &["audit", "--limit", "100"]);
    assert!(
        audit["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["action"] == "publication.recover")
    );
}

#[test]
fn crash_after_pointer_switch_converges_to_new_generation() {
    let (env, _s1, s2, v, _g) = crash_at("publish.after_switch");
    assert_eq!(v["channel"]["current_publication"]["snapshot"], s2.as_str());
    assert_eq!(v["retry"]["operation"]["state"], "succeeded");
    let pubs = j(&env, &["publications", "deb", "stable"]);
    assert_eq!(pubs["items"][0]["state"], "committed");
    assert_eq!(pubs["items"][1]["state"], "superseded");
}

#[test]
fn crash_during_staging_and_import() {
    for p in [
        "publish.staging",
        "publish.after_payloads",
        "publish.before_verify",
    ] {
        let (_env, s1, _, v, _g) = crash_at(p);
        assert_eq!(
            v["channel"]["current_publication"]["snapshot"],
            s1.as_str(),
            "{p}"
        );
    }
    // Crash after the object is committed but before the catalog row exists:
    // the orphan object is reused on retry.
    let env = env();
    let mut m = start(&env, Some("import.after_object"));
    let sock = env.cfg.paths.socket.display().to_string();
    let f = fixture("deb/santa-gz_1.0-1_amd64.deb");
    assert_eq!(
        run(&[
            "--socket",
            &sock,
            "artifact",
            "import",
            "--format",
            "deb",
            f.to_str().unwrap()
        ])
        .0,
        5
    );
    let _ = m.wait();
    let _g = Guard(start(&env, None));
    let v = j(
        &env,
        &["artifact", "import", "--format", "deb", f.to_str().unwrap()],
    );
    assert_eq!(v["created"], true);
}
