//! Command-line interface. Repository management commands are API clients;
//! the local-only commands (marked below) operate on operator-controlled
//! local paths and never on paths chosen by a remote caller (S-090, S-091).

use std::path::PathBuf;
use std::time::Duration;

use clap::{Args, Parser, Subcommand};
use hyper::Method;

use crate::client::{CliError, Client, Endpoint, exit};
use crate::http::percent_encode as enc;

#[derive(Parser, Debug)]
#[command(name = "santa", version = env!("SANTA_VERSION_LINE"), about = "Minimal universal package repository manager", long_about = None)]
pub struct Cli {
    /// Local management socket (default /run/santa/manage.sock; env SANTA_SOCKET).
    #[arg(long, global = true, env = "SANTA_SOCKET")]
    pub socket: Option<PathBuf>,
    /// Remote management endpoint, https://host:port (mutual TLS; env SANTA_ENDPOINT).
    #[arg(long, global = true, env = "SANTA_ENDPOINT")]
    pub endpoint: Option<String>,
    /// CA certificate(s) used to verify the remote management server.
    #[arg(long, global = true, env = "SANTA_CA_CERT")]
    pub ca_cert: Option<PathBuf>,
    /// Client certificate (PEM) for remote management.
    #[arg(long, global = true, env = "SANTA_CLIENT_CERT")]
    pub client_cert: Option<PathBuf>,
    /// Client private key (PEM file path; never the key itself).
    #[arg(long, global = true, env = "SANTA_CLIENT_KEY")]
    pub client_key: Option<PathBuf>,
    /// Machine-readable JSON on stdout.
    #[arg(long, global = true)]
    pub json: bool,
    /// Request timeout in seconds.
    #[arg(long, global = true, default_value_t = 3600)]
    pub timeout: u64,
    #[command(subcommand)]
    pub cmd: Cmd,
}

#[derive(Subcommand, Debug)]
pub enum Cmd {
    /// Run the management service (catalog, imports, publication, signing).
    Manage {
        #[arg(long)]
        config: PathBuf,
    },
    /// Run the anonymous read-only distribution server.
    Serve {
        #[arg(long)]
        config: PathBuf,
    },
    /// Management readiness and operational status (expiry warnings, capacity).
    Status,
    /// Server version and capabilities.
    ServerVersion,
    #[command(subcommand)]
    Repo(RepoCmd),
    #[command(subcommand)]
    Channel(ChannelCmd),
    #[command(subcommand)]
    Artifact(ArtifactCmd),
    #[command(subcommand)]
    Draft(DraftCmd),
    #[command(subcommand)]
    Snapshot(SnapshotCmd),
    /// Copy a snapshot's membership into a channel draft:
    /// `promote REPO TARGET --snapshot ID` or `promote REPO SOURCE TARGET --snapshot ID`.
    Promote {
        repo: String,
        channels: Vec<String>,
        #[arg(long)]
        snapshot: String,
    },
    /// Publish an explicit snapshot (or --refresh the current one).
    Publish {
        repo: String,
        channel: String,
        #[arg(long, conflicts_with = "refresh")]
        snapshot: Option<String>,
        #[arg(long)]
        refresh: bool,
        #[arg(long)]
        idempotency_key: Option<String>,
        #[arg(long)]
        expected_revision: Option<i64>,
    },
    /// Republish a previously published snapshot as a fresh generation.
    Rollback {
        repo: String,
        channel: String,
        #[arg(long)]
        snapshot: String,
        #[arg(long)]
        idempotency_key: Option<String>,
    },
    /// Publication history of a channel.
    Publications { repo: String, channel: String },
    /// Durable operation result / recovery state.
    Operation { id: String },
    /// Prepare and download a portable publication bundle.
    Export {
        publication: String,
        #[arg(long)]
        output: PathBuf,
    },
    #[command(subcommand)]
    Gc(GcCmd),
    /// Management audit history.
    Audit {
        #[arg(long, default_value_t = 50)]
        limit: u32,
        #[arg(long)]
        cursor: Option<String>,
    },
    /// Public fingerprints of signing and trusted package keys.
    Keys,
    // ---- Local-only operations ----
    /// (local-only) Create the directory layout for a management configuration.
    Init {
        #[arg(long)]
        config: PathBuf,
    },
    /// (local-only) Validate a configuration file.
    ConfigCheck {
        #[arg(long)]
        config: PathBuf,
        /// Validate a serve configuration instead of a manage configuration.
        #[arg(long)]
        serve: bool,
    },
    #[command(subcommand)]
    Key(KeyCmd),
    /// (local-only) Verify a generic manifest and optionally an artifact (consumer side).
    Verify(VerifyArgs),
    /// (local-only) Consistent backup of a quiesced management root.
    Backup {
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// (local-only) Verify a backup directory (dry run).
    BackupVerify { dir: PathBuf },
    /// (local-only) Restore a backup into an empty management root.
    Restore {
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        from: PathBuf,
    },
    /// (local-only) Activate a verified publication bundle on a distribution host.
    Activate {
        #[arg(long)]
        bundle: PathBuf,
        /// Published root served by `santa serve` or a static server.
        #[arg(long)]
        root: PathBuf,
        /// Independently obtained repository public key.
        #[arg(long)]
        key: PathBuf,
        /// Minimum retention of superseded generations, counted from supersession.
        #[arg(long, default_value_t = 14)]
        retain_days: u32,
        /// Client grace added to the superseded metadata validity.
        #[arg(long, default_value_t = 24)]
        client_grace_hours: u32,
        /// Deliberately activate a revision that is not newer than the active one.
        #[arg(long)]
        allow_older: bool,
    },
    /// (local-only) Integrity check of a stopped management root (catalog + objects).
    Check {
        #[arg(long)]
        config: PathBuf,
    },
}

#[derive(Subcommand, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum RepoCmd {
    /// Create a repository.
    Create {
        name: String,
        #[arg(long = "type")]
        kind: String,
        /// Fingerprint of a provisioned repository signing key.
        #[arg(long)]
        signing_key: String,
        /// Full settings as JSON (overrides convenience flags).
        #[arg(long)]
        settings: Option<String>,
        #[arg(long)]
        origin: Option<String>,
        #[arg(long)]
        label: Option<String>,
        #[arg(long)]
        suite: Option<String>,
        #[arg(long)]
        codename: Option<String>,
        #[arg(long = "component")]
        components: Vec<String>,
        #[arg(long = "arch")]
        architectures: Vec<String>,
        #[arg(long)]
        valid_days: Option<u32>,
        /// RPM: trusted package-signing key fingerprint (repeatable).
        #[arg(long = "trusted-key")]
        trusted_keys: Vec<String>,
    },
    List,
    Show {
        name: String,
    },
    /// Replace the repository's trusted RPM package-signing keys (withdrawal takes effect immediately).
    SetTrustedKeys {
        name: String,
        #[arg(long = "trusted-key", required = true)]
        trusted_keys: Vec<String>,
    },
    /// Rotate: use another loaded signing key for future publications.
    SetSigningKey {
        name: String,
        #[arg(long)]
        signing_key: String,
    },
    Delete {
        name: String,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum ChannelCmd {
    Create { repo: String, name: String },
    List { repo: String },
    Show { repo: String, name: String },
}

#[derive(Subcommand, Debug)]
pub enum ArtifactCmd {
    /// Stream a local file to the management API.
    Import {
        file: PathBuf,
        #[arg(long)]
        format: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long = "pkg-version")]
        version: Option<String>,
        #[arg(long)]
        variant: Option<String>,
        #[arg(long)]
        filename: Option<String>,
        #[arg(long)]
        display_name: Option<String>,
        /// Fail unless the uploaded bytes have this sha256.
        #[arg(long)]
        expected_sha256: Option<String>,
    },
    List {
        #[arg(long)]
        format: Option<String>,
        #[arg(long, default_value_t = 100)]
        limit: u32,
        #[arg(long)]
        cursor: Option<String>,
    },
    /// Show an artifact's metadata and current trust evaluation.
    Show {
        /// SHA-256 digest: 64 lower-case hexadecimal characters, optionally
        /// prefixed with `sha256:`.
        digest: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum DraftCmd {
    Show {
        repo: String,
        channel: String,
    },
    /// Add artifacts (revision-checked read-modify-write via the API).
    Add {
        repo: String,
        channel: String,
        digests: Vec<String>,
        #[arg(long, default_value = "")]
        component: String,
    },
    Remove {
        repo: String,
        channel: String,
        digests: Vec<String>,
    },
    /// Replace the draft from a JSON file `{"members": [{"sha256":..,"placement":..}]}`.
    Set {
        repo: String,
        channel: String,
        #[arg(long)]
        from_file: PathBuf,
    },
}

#[derive(Subcommand, Debug)]
pub enum SnapshotCmd {
    Create {
        repo: String,
        channel: String,
        #[arg(long)]
        pin: bool,
        #[arg(long)]
        expected_revision: Option<i64>,
    },
    List {
        repo: String,
    },
    Show {
        repo: String,
        id: String,
    },
    Pin {
        repo: String,
        id: String,
    },
    Unpin {
        repo: String,
        id: String,
    },
    Delete {
        repo: String,
        id: String,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum GcCmd {
    /// Non-destructive plan.
    Plan,
    /// Apply a plan after revalidation.
    Apply {
        #[arg(long)]
        plan: String,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum KeyCmd {
    /// (local-only) Generate a repository signing key into a directory (0600).
    Generate {
        #[arg(long)]
        out_dir: PathBuf,
        #[arg(long, default_value = "Santa repository signing key")]
        uid: String,
    },
    /// (local-only) Show the fingerprint of a public or secret key file.
    Show { file: PathBuf },
    /// (local-only) Export the public certificate of a secret key file.
    Public {
        file: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
}

#[derive(Args, Debug)]
pub struct VerifyArgs {
    #[arg(long)]
    pub manifest: PathBuf,
    #[arg(long)]
    pub signature: PathBuf,
    /// Explicitly trusted public key.
    #[arg(long)]
    pub key: PathBuf,
    /// Artifact file to verify against the manifest.
    #[arg(long)]
    pub artifact: Option<PathBuf>,
    /// Manifest entry file name (defaults to the artifact's file name).
    #[arg(long)]
    pub entry: Option<String>,
}

fn out(json: bool, v: &serde_json::Value, human: impl FnOnce(&serde_json::Value) -> String) {
    if json {
        println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
    } else {
        let s = human(v);
        if !s.is_empty() {
            println!("{s}");
        }
    }
}

fn s(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => "-".into(),
        o => o.to_string(),
    }
}

fn client(cli: &Cli) -> Result<Client, CliError> {
    let t = Duration::from_secs(cli.timeout.max(1));
    if let Some(ep) = &cli.endpoint {
        let (host, port) = crate::client::parse_endpoint(ep)?;
        let ca = cli.ca_cert.as_ref().ok_or_else(|| {
            CliError::new(exit::INVALID, "--ca-cert is required for remote endpoints")
        })?;
        let cfg =
            crate::tls::client_config(ca, cli.client_cert.as_deref(), cli.client_key.as_deref())?;
        return Ok(Client::new(
            Endpoint::Tls {
                host,
                port,
                config: cfg,
            },
            t,
        ));
    }
    let sock = cli
        .socket
        .clone()
        .unwrap_or_else(|| PathBuf::from("/run/santa/manage.sock"));
    Ok(Client::new(Endpoint::Unix(sock), t))
}

fn local_err(e: crate::error::Error) -> CliError {
    let mut c = CliError::from(e.clone());
    c.body = e.details.map(|d| serde_json::json!({"details": d}));
    c
}

/// Runs the CLI and returns the process exit code.
pub fn run(cli: Cli) -> i32 {
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(16)
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("santa: cannot start runtime: {e}");
            return exit::FAILURE;
        }
    };
    match rt.block_on(dispatch(cli)) {
        Ok(()) => exit::OK,
        Err(e) => {
            eprintln!("santa: {}", e.message);
            e.exit
        }
    }
}

async fn dispatch(cli: Cli) -> Result<(), CliError> {
    let json = cli.json;
    match &cli.cmd {
        Cmd::Manage { config } => {
            let cfg = crate::config::ManageConfig::load(config).map_err(local_err)?;
            crate::api::run_manage(cfg).await.map_err(local_err)
        }
        Cmd::Serve { config } => {
            let cfg = crate::config::ServeConfig::load(config).map_err(local_err)?;
            crate::serve::run_serve(cfg).await.map_err(local_err)
        }
        Cmd::Init { config } => {
            let cfg = crate::config::ManageConfig::load(config).map_err(local_err)?;
            crate::manager::init_layout(&cfg).map_err(local_err)?;
            out(json, &serde_json::json!({"initialized": true}), |_| {
                "layout initialized".into()
            });
            Ok(())
        }
        Cmd::ConfigCheck { config, serve } => {
            if *serve {
                let c = crate::config::ServeConfig::load(config).map_err(local_err)?;
                crate::serve::check_root(&c).map_err(local_err)?;
            } else {
                crate::config::ManageConfig::load(config).map_err(local_err)?;
            }
            out(json, &serde_json::json!({"valid": true}), |_| {
                "configuration is valid".into()
            });
            Ok(())
        }
        Cmd::Key(k) => key_cmd(k, json),
        Cmd::Verify(a) => verify_cmd(a, json),
        Cmd::Backup { config, output } => {
            let cfg = crate::config::ManageConfig::load(config).map_err(local_err)?;
            let v = crate::backup::backup(&cfg, output).map_err(local_err)?;
            out(json, &v, |v| {
                format!("backup written: {} objects", s(&v["objects"]))
            });
            Ok(())
        }
        Cmd::BackupVerify { dir } => {
            let v = crate::backup::verify(dir).map_err(local_err)?;
            out(json, &v, |v| {
                format!(
                    "backup OK: {} objects, schema {}",
                    s(&v["objects"]),
                    s(&v["schema_version"])
                )
            });
            Ok(())
        }
        Cmd::Restore { config, from } => {
            let cfg = crate::config::ManageConfig::load(config).map_err(local_err)?;
            let v = crate::backup::restore(&cfg, from).map_err(local_err)?;
            out(json, &v, |v| {
                format!("restored {} objects; {}", s(&v["objects"]), s(&v["note"]))
            });
            Ok(())
        }
        Cmd::Activate {
            bundle,
            root,
            key,
            retain_days,
            client_grace_hours,
            allow_older,
        } => {
            let mut trust = crate::openpgp::TrustSet::new();
            let data = std::fs::read(key)
                .map_err(|e| CliError::new(exit::INVALID, format!("cannot read key: {e}")))?;
            trust.add_certs(&data).map_err(local_err)?;
            let opts = crate::manager::export::ActivateOptions {
                retention: crate::manager::publish::RetentionPolicy {
                    min_days: *retain_days,
                    client_grace_hours: *client_grace_hours,
                },
                allow_older: *allow_older,
                max_manifest: 64 * 1024 * 1024,
                at_time: None,
            };
            let v = crate::manager::export::activate_bundle_with(bundle, root, &trust, &opts)
                .map_err(local_err)?;
            out(json, &v, |v| {
                format!(
                    "activated {} (publication {}, signer {})",
                    s(&v["activated"]),
                    s(&v["publication"]),
                    s(&v["signer"])
                )
            });
            Ok(())
        }
        Cmd::Check { config } => {
            let cfg = crate::config::ManageConfig::load(config).map_err(local_err)?;
            let m = tokio::task::spawn_blocking(move || crate::manager::Manager::open(cfg))
                .await
                .map_err(|_| CliError::new(exit::FAILURE, "task failed"))?
                .map_err(local_err)?;
            let v = tokio::task::spawn_blocking(move || m.scrub())
                .await
                .map_err(|_| CliError::new(exit::FAILURE, "task failed"))?
                .map_err(local_err)?;
            let bad = v["problems"]
                .as_array()
                .map(|a| !a.is_empty())
                .unwrap_or(false);
            out(json, &v, |v| {
                format!(
                    "checked {} objects, {} problems",
                    s(&v["checked"]),
                    v["problems"].as_array().map(|a| a.len()).unwrap_or(0)
                )
            });
            if bad {
                Err(CliError::new(exit::FAILURE, "integrity problems found"))
            } else {
                Ok(())
            }
        }
        _ => remote(&cli, json).await,
    }
}

fn key_cmd(k: &KeyCmd, json: bool) -> Result<(), CliError> {
    use std::os::unix::fs::PermissionsExt;
    match k {
        KeyCmd::Generate { out_dir, uid } => {
            // Santa signing keys are always v4 Ed25519 (review R-11).
            let key =
                crate::openpgp::SigningKey::generate(uid, crate::openpgp::KeyProfile::Ed25519)
                    .map_err(local_err)?;
            let fpr = key.fingerprint().to_string();
            let sk = out_dir.join(format!("{fpr}.key"));
            let pk = out_dir.join(format!("{fpr}.asc"));
            crate::fsutil::write_new(
                &sk,
                key.secret_armored().map_err(local_err)?.as_bytes(),
                0o600,
            )
            .map_err(local_err)?;
            std::fs::set_permissions(&sk, std::fs::Permissions::from_mode(0o600))
                .map_err(|e| CliError::new(exit::FAILURE, e.to_string()))?;
            crate::fsutil::write_new(
                &pk,
                key.public_armored().map_err(local_err)?.as_bytes(),
                0o644,
            )
            .map_err(local_err)?;
            let v = serde_json::json!({"fingerprint": fpr, "secret_key": sk.display().to_string(), "public_key": pk.display().to_string()});
            out(json, &v, |v| {
                format!(
                    "generated signing key {}\n  secret: {} (keep private, back up offline)\n  public: {}",
                    s(&v["fingerprint"]),
                    s(&v["secret_key"]),
                    s(&v["public_key"])
                )
            });
            Ok(())
        }
        KeyCmd::Show { file } => {
            let data = std::fs::read(file)
                .map_err(|e| CliError::new(exit::INVALID, format!("cannot read key: {e}")))?;
            let fpr = if data.windows(10).any(|w| w == b"PRIVATE KE") {
                crate::openpgp::SigningKey::from_armored(&String::from_utf8_lossy(&data))
                    .map_err(local_err)?
                    .fingerprint()
                    .to_string()
            } else {
                let mut t = crate::openpgp::TrustSet::new();
                t.add_certs(&data).map_err(local_err)?.join(",")
            };
            out(json, &serde_json::json!({"fingerprint": fpr}), |v| {
                s(&v["fingerprint"])
            });
            Ok(())
        }
        KeyCmd::Public { file, output } => {
            let k = crate::openpgp::SigningKey::from_armored(
                &std::fs::read_to_string(file)
                    .map_err(|e| CliError::new(exit::INVALID, e.to_string()))?,
            )
            .map_err(local_err)?;
            crate::fsutil::write_new(
                output,
                k.public_armored().map_err(local_err)?.as_bytes(),
                0o644,
            )
            .map_err(local_err)?;
            out(
                json,
                &serde_json::json!({"fingerprint": k.fingerprint()}),
                |v| format!("wrote public key {}", s(&v["fingerprint"])),
            );
            Ok(())
        }
    }
}

fn verify_cmd(a: &VerifyArgs, json: bool) -> Result<(), CliError> {
    let rd = |p: &PathBuf| {
        std::fs::read(p)
            .map_err(|e| CliError::new(exit::INVALID, format!("cannot read {}: {e}", p.display())))
    };
    let mut trust = crate::openpgp::TrustSet::new();
    trust.add_certs(&rd(&a.key)?).map_err(local_err)?;
    let (m, signer) = crate::backend::generic::verify_manifest(
        &rd(&a.manifest)?,
        &rd(&a.signature)?,
        &trust,
        crate::util::now_unix(),
        64 * 1024 * 1024,
    )
    .map_err(local_err)?;
    let mut v = serde_json::json!({"manifest": "valid", "signer": signer, "publication": m.publication, "expires_at": m.expires_at, "artifacts": m.artifacts.len()});
    if let Some(art) = &a.artifact {
        let name = a.entry.clone().unwrap_or_else(|| {
            art.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string()
        });
        let entries: Vec<_> = m.artifacts.iter().filter(|e| e.filename == name).collect();
        let entry = match entries.as_slice() {
            [e] => *e,
            [] => {
                return Err(CliError::new(
                    exit::FAILURE,
                    format!("no manifest entry for {name}"),
                ));
            }
            _ => {
                return Err(CliError::new(
                    exit::INVALID,
                    format!("multiple manifest entries for {name}; disambiguate with --entry"),
                ));
            }
        };
        let f = std::fs::File::open(art)
            .map_err(|e| CliError::new(exit::INVALID, format!("cannot open artifact: {e}")))?;
        crate::backend::generic::verify_artifact(entry, f).map_err(local_err)?;
        v["artifact"] = serde_json::json!({"file": name, "sha256": entry.sha256, "size": entry.size, "result": "valid"});
    }
    out(json, &v, |v| {
        format!(
            "manifest valid (signer {}, expires {}){}",
            s(&v["signer"]),
            s(&v["expires_at"]),
            if v["artifact"].is_object() {
                format!("; artifact {} valid", s(&v["artifact"]["file"]))
            } else {
                String::new()
            }
        )
    });
    Ok(())
}

fn repo_settings(kind: &str, a: &RepoCmd) -> Result<serde_json::Value, CliError> {
    let RepoCmd::Create {
        settings,
        origin,
        label,
        suite,
        codename,
        components,
        architectures,
        valid_days,
        name,
        ..
    } = a
    else {
        return Ok(serde_json::json!({}));
    };
    if let Some(sj) = settings {
        return serde_json::from_str(sj).map_err(|e| {
            CliError::new(exit::INVALID, format!("--settings is not valid JSON: {e}"))
        });
    }
    Ok(match kind {
        "apt" | "deb" => {
            let mut v = serde_json::json!({
                "origin": origin.clone().unwrap_or_else(|| name.clone()),
                "label": label.clone().unwrap_or_else(|| name.clone()),
                "suite": suite.clone().unwrap_or_else(|| "stable".into()),
                "codename": codename.clone().or_else(|| suite.clone()).unwrap_or_else(|| "stable".into()),
                "components": if components.is_empty() { vec!["main".to_string()] } else { components.clone() },
                "architectures": if architectures.is_empty() { vec!["amd64".to_string(), "arm64".to_string()] } else { architectures.clone() },
            });
            if let Some(d) = valid_days {
                v["valid_days"] = serde_json::json!(d);
            }
            v
        }
        "rpm" => {
            serde_json::json!({"architectures": if architectures.is_empty() { vec!["x86_64".to_string(), "aarch64".to_string()] } else { architectures.clone() }})
        }
        _ => match valid_days {
            Some(d) => serde_json::json!({"valid_days": d}),
            None => serde_json::json!({}),
        },
    })
}

async fn draft_modify(
    c: &Client,
    repo: &str,
    channel: &str,
    add: &[String],
    remove: &[String],
    component: &str,
) -> Result<serde_json::Value, CliError> {
    let path = format!(
        "/v1/repositories/{}/channels/{}/draft",
        enc(repo),
        enc(channel)
    );
    let d = c.json(Method::GET, &path, None).await?;
    let mut members: Vec<serde_json::Value> = d["members"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|m| serde_json::json!({"sha256": m["sha256"], "placement": m["placement"]}))
        .collect();
    let norm = |x: &str| {
        if x.starts_with("sha256:") {
            x.to_string()
        } else {
            format!("sha256:{x}")
        }
    };
    for a in add {
        let a = norm(a);
        if !members
            .iter()
            .any(|m| m["sha256"] == a.as_str() && m["placement"] == component)
        {
            members.push(serde_json::json!({"sha256": a, "placement": component}));
        }
    }
    let rm: Vec<String> = remove.iter().map(|r| norm(r)).collect();
    members.retain(|m| !rm.iter().any(|r| m["sha256"] == r.as_str()));
    c.json(
        Method::PUT,
        &path,
        Some(serde_json::json!({"expected_revision": d["revision"], "members": members})),
    )
    .await
}

fn print_table(rows: &[Vec<String>]) -> String {
    let n = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    let w: Vec<usize> = (0..n)
        .map(|i| {
            rows.iter()
                .map(|r| r.get(i).map(|c| c.len()).unwrap_or(0))
                .max()
                .unwrap_or(0)
        })
        .collect();
    rows.iter()
        .map(|r| {
            r.iter()
                .enumerate()
                .map(|(i, c)| format!("{c:<w$}", w = w[i]))
                .collect::<Vec<_>>()
                .join("  ")
                .trim_end()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

async fn remote(cli: &Cli, json: bool) -> Result<(), CliError> {
    let c = client(cli)?;
    match &cli.cmd {
        Cmd::Status => {
            let v = c.json(Method::GET, "/v1/status", None).await?;
            out(json, &v, |v| {
                let mut s1 = format!("status: {}", s(&v["status"]));
                for w in v["metadata_expiry_warnings"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                {
                    s1.push_str(&format!(
                        "\nwarning: {}/{} metadata valid until {}{}",
                        s(&w["repository"]),
                        s(&w["channel"]),
                        s(&w["valid_until"]),
                        if w["expired"] == true {
                            " (EXPIRED)"
                        } else {
                            ""
                        }
                    ));
                }
                s1
            });
        }
        Cmd::ServerVersion => {
            let v = c.json(Method::GET, "/v1/version", None).await?;
            out(json, &v, |v| {
                format!(
                    "santa {} (api {}), identity {} [{}]",
                    s(&v["version"]),
                    s(&v["api"]),
                    s(&v["identity"]["id"]),
                    s(&v["identity"]["scope"])
                )
            });
        }
        Cmd::Keys => {
            let v = c.json(Method::GET, "/v1/keys", None).await?;
            out(json, &v, |v| {
                let mut rows = vec![vec!["PURPOSE".into(), "FINGERPRINT".into()]];
                for k in v["signing_keys"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .chain(v["trusted_package_keys"].as_array().into_iter().flatten())
                {
                    rows.push(vec![s(&k["purpose"]), s(&k["fingerprint"])]);
                }
                print_table(&rows)
            });
        }
        Cmd::Repo(r) => match r {
            RepoCmd::Create {
                name,
                kind,
                signing_key,
                trusted_keys,
                ..
            } => {
                let settings = repo_settings(kind, r)?;
                let v = c.json(Method::POST, "/v1/repositories", Some(serde_json::json!({"name": name, "format": if kind == "deb" { "apt" } else { kind.as_str() }, "signing_key": signing_key, "settings": settings, "trusted_keys": trusted_keys}))).await?;
                out(json, &v, |v| {
                    format!("created {} repository {}", s(&v["format"]), s(&v["name"]))
                });
            }
            RepoCmd::List => {
                let v = c
                    .json(Method::GET, "/v1/repositories?limit=1000", None)
                    .await?;
                out(json, &v, |v| {
                    let mut rows = vec![vec![
                        "NAME".into(),
                        "FORMAT".into(),
                        "CHANNELS".into(),
                        "SIGNING KEY".into(),
                    ]];
                    for r in v["items"].as_array().into_iter().flatten() {
                        rows.push(vec![
                            s(&r["name"]),
                            s(&r["format"]),
                            r["channels"]
                                .as_array()
                                .map(|a| a.iter().map(s).collect::<Vec<_>>().join(","))
                                .unwrap_or_default(),
                            s(&r["signing_key"]),
                        ]);
                    }
                    print_table(&rows)
                });
            }
            RepoCmd::Show { name } => {
                let v = c
                    .json(
                        Method::GET,
                        &format!("/v1/repositories/{}", enc(name)),
                        None,
                    )
                    .await?;
                out(json, &v, |v| {
                    serde_json::to_string_pretty(v).unwrap_or_default()
                });
            }
            RepoCmd::SetTrustedKeys { name, trusted_keys } => {
                let v = c
                    .json(
                        Method::PUT,
                        &format!("/v1/repositories/{}/trusted-keys", enc(name)),
                        Some(serde_json::json!({"trusted_keys": trusted_keys})),
                    )
                    .await?;
                out(json, &v, |v| {
                    format!(
                        "repository {} now trusts package keys {}",
                        s(&v["name"]),
                        s(&v["trusted_keys"])
                    )
                });
            }
            RepoCmd::SetSigningKey { name, signing_key } => {
                let v = c
                    .json(
                        Method::PUT,
                        &format!("/v1/repositories/{}/signing-key", enc(name)),
                        Some(serde_json::json!({"signing_key": signing_key})),
                    )
                    .await?;
                out(json, &v, |v| {
                    format!(
                        "repository {} now signs with {} (publish or refresh to apply)",
                        s(&v["name"]),
                        s(&v["signing_key"])
                    )
                });
            }
            RepoCmd::Delete { name, yes } => {
                if !yes {
                    return Err(CliError::new(
                        exit::INVALID,
                        "refusing to delete without --yes",
                    ));
                }
                let v = c
                    .json(
                        Method::DELETE,
                        &format!("/v1/repositories/{}?confirm={}", enc(name), enc(name)),
                        None,
                    )
                    .await?;
                out(json, &v, |_| format!("deleted repository {name}"));
            }
        },
        Cmd::Channel(ch) => match ch {
            ChannelCmd::Create { repo, name } => {
                let v = c
                    .json(
                        Method::POST,
                        &format!("/v1/repositories/{}/channels", enc(repo)),
                        Some(serde_json::json!({"name": name})),
                    )
                    .await?;
                out(json, &v, |v| {
                    format!(
                        "created channel {}/{} at {}",
                        s(&v["repository"]),
                        s(&v["name"]),
                        s(&v["path"])
                    )
                });
            }
            ChannelCmd::List { repo } => {
                let v = c
                    .json(
                        Method::GET,
                        &format!("/v1/repositories/{}/channels", enc(repo)),
                        None,
                    )
                    .await?;
                out(json, &v, |v| {
                    let mut rows = vec![vec![
                        "CHANNEL".into(),
                        "DRAFT REV".into(),
                        "PUBLISH REV".into(),
                        "SNAPSHOT".into(),
                        "VALID UNTIL".into(),
                    ]];
                    for c in v["items"].as_array().into_iter().flatten() {
                        rows.push(vec![
                            s(&c["name"]),
                            s(&c["draft_revision"]),
                            s(&c["publish_revision"]),
                            s(&c["current_publication"]["snapshot"]),
                            s(&c["current_publication"]["valid_until"]),
                        ]);
                    }
                    print_table(&rows)
                });
            }
            ChannelCmd::Show { repo, name } => {
                let v = c
                    .json(
                        Method::GET,
                        &format!("/v1/repositories/{}/channels/{}", enc(repo), enc(name)),
                        None,
                    )
                    .await?;
                out(json, &v, |v| {
                    serde_json::to_string_pretty(v).unwrap_or_default()
                });
            }
        },
        Cmd::Artifact(a) => match a {
            ArtifactCmd::Import {
                file,
                format,
                name,
                version,
                variant,
                filename,
                display_name,
                expected_sha256,
            } => {
                let mut q = format!("/v1/artifacts?format={}", enc(format));
                let dn = display_name.clone().or_else(|| {
                    file.file_name()
                        .and_then(|n| n.to_str())
                        .map(str::to_string)
                });
                for (k, v) in [
                    ("name", name),
                    ("version", version),
                    ("variant", variant),
                    ("filename", filename),
                    ("display_name", &dn),
                    ("expected_sha256", expected_sha256),
                ] {
                    if let Some(v) = v {
                        q.push_str(&format!("&{k}={}", enc(v)));
                    }
                }
                let v = c.upload(&q, file).await?;
                out(json, &v, |v| {
                    format!(
                        "{} {} {} ({} bytes){}",
                        if v["created"] == true {
                            "imported"
                        } else {
                            "already present"
                        },
                        s(&v["sha256"]),
                        s(&v["coordinate"]),
                        s(&v["size"]),
                        v["signer"]
                            .as_str()
                            .map(|f| format!(", signer {f}"))
                            .unwrap_or_default()
                    )
                });
            }
            ArtifactCmd::List {
                format,
                limit,
                cursor,
            } => {
                let mut q = format!("/v1/artifacts?limit={limit}");
                if let Some(f) = format {
                    q.push_str(&format!("&format={}", enc(f)));
                }
                if let Some(cu) = cursor {
                    q.push_str(&format!("&cursor={}", enc(cu)));
                }
                let v = c.json(Method::GET, &q, None).await?;
                out(json, &v, |v| {
                    let mut rows = vec![vec![
                        "SHA256".into(),
                        "FORMAT".into(),
                        "COORDINATE".into(),
                        "SIZE".into(),
                    ]];
                    for a in v["items"].as_array().into_iter().flatten() {
                        rows.push(vec![
                            s(&a["sha256"]),
                            s(&a["format"]),
                            s(&a["coordinate"]),
                            s(&a["size"]),
                        ]);
                    }
                    let mut t = print_table(&rows);
                    if let Some(n) = v["next_cursor"].as_str() {
                        t.push_str(&format!("\n(more: --cursor {n})"));
                    }
                    t
                });
            }
            ArtifactCmd::Show { digest } => {
                // RP-01: the documented grammar is a bare 64-character
                // lower-case hex SHA-256 digest or `sha256:<that>`. Normalize
                // it to the canonical bare form before any request; anything
                // else is rejected locally (exit 2) and never reaches the API.
                let d = crate::util::Sha256Digest::parse(digest)?;
                let v = c
                    .json(Method::GET, &format!("/v1/artifacts/{}", d.hex()), None)
                    .await?;
                out(json, &v, |v| {
                    serde_json::to_string_pretty(v).unwrap_or_default()
                });
            }
        },
        Cmd::Draft(d) => {
            let v = match d {
                DraftCmd::Show { repo, channel } => {
                    c.json(
                        Method::GET,
                        &format!(
                            "/v1/repositories/{}/channels/{}/draft",
                            enc(repo),
                            enc(channel)
                        ),
                        None,
                    )
                    .await?
                }
                DraftCmd::Add {
                    repo,
                    channel,
                    digests,
                    component,
                } => draft_modify(&c, repo, channel, digests, &[], component).await?,
                DraftCmd::Remove {
                    repo,
                    channel,
                    digests,
                } => draft_modify(&c, repo, channel, &[], digests, "").await?,
                DraftCmd::Set {
                    repo,
                    channel,
                    from_file,
                } => {
                    let text = std::fs::read_to_string(from_file)
                        .map_err(|e| CliError::new(exit::INVALID, e.to_string()))?;
                    let mut body: serde_json::Value = serde_json::from_str(&text)
                        .map_err(|e| CliError::new(exit::INVALID, format!("invalid JSON: {e}")))?;
                    let path = format!(
                        "/v1/repositories/{}/channels/{}/draft",
                        enc(repo),
                        enc(channel)
                    );
                    if body.get("expected_revision").is_none() {
                        body["expected_revision"] =
                            c.json(Method::GET, &path, None).await?["revision"].clone();
                    }
                    c.json(Method::PUT, &path, Some(body)).await?
                }
            };
            out(json, &v, |v| {
                let mut rows = vec![vec![
                    "PLACEMENT".into(),
                    "COORDINATE".into(),
                    "SHA256".into(),
                ]];
                for m in v["members"].as_array().into_iter().flatten() {
                    rows.push(vec![
                        s(&m["placement"]),
                        s(&m["coordinate"]),
                        s(&m["sha256"]),
                    ]);
                }
                format!(
                    "draft {}/{} revision {}\n{}",
                    s(&v["repository"]),
                    s(&v["channel"]),
                    s(&v["revision"]),
                    print_table(&rows)
                )
            });
        }
        Cmd::Snapshot(sn) => match sn {
            SnapshotCmd::Create {
                repo,
                channel,
                pin,
                expected_revision,
            } => {
                let v = c.json(Method::POST, &format!("/v1/repositories/{}/snapshots", enc(repo)), Some(serde_json::json!({"channel": channel, "pinned": pin, "expected_revision": expected_revision}))).await?;
                out(json, &v, |v| s(&v["id"]).to_string());
            }
            SnapshotCmd::List { repo } => {
                let v = c
                    .json(
                        Method::GET,
                        &format!("/v1/repositories/{}/snapshots?limit=1000", enc(repo)),
                        None,
                    )
                    .await?;
                out(json, &v, |v| {
                    let mut rows = vec![vec![
                        "SNAPSHOT".into(),
                        "CHANNEL".into(),
                        "MEMBERS".into(),
                        "PINNED".into(),
                        "CREATED".into(),
                    ]];
                    for x in v["items"].as_array().into_iter().flatten() {
                        rows.push(vec![
                            s(&x["id"]),
                            s(&x["source_channel"]),
                            s(&x["member_count"]),
                            s(&x["pinned"]),
                            s(&x["created_at"]),
                        ]);
                    }
                    print_table(&rows)
                });
            }
            SnapshotCmd::Show { repo, id } => {
                let v = c
                    .json(
                        Method::GET,
                        &format!("/v1/repositories/{}/snapshots/{}", enc(repo), enc(id)),
                        None,
                    )
                    .await?;
                out(json, &v, |v| {
                    serde_json::to_string_pretty(v).unwrap_or_default()
                });
            }
            SnapshotCmd::Pin { repo, id } | SnapshotCmd::Unpin { repo, id } => {
                let pinned = matches!(sn, SnapshotCmd::Pin { .. });
                let v = c
                    .json(
                        Method::POST,
                        &format!("/v1/repositories/{}/snapshots/{}/pin", enc(repo), enc(id)),
                        Some(serde_json::json!({"pinned": pinned})),
                    )
                    .await?;
                out(json, &v, |v| {
                    format!("{} pinned={}", s(&v["id"]), s(&v["pinned"]))
                });
            }
            SnapshotCmd::Delete { repo, id, yes } => {
                if !yes {
                    return Err(CliError::new(
                        exit::INVALID,
                        "refusing to delete without --yes",
                    ));
                }
                let v = c
                    .json(
                        Method::DELETE,
                        &format!(
                            "/v1/repositories/{}/snapshots/{}?confirm=true",
                            enc(repo),
                            enc(id)
                        ),
                        None,
                    )
                    .await?;
                out(json, &v, |_| format!("deleted snapshot {id}"));
            }
        },
        Cmd::Promote {
            repo,
            channels,
            snapshot,
        } => {
            let target = match channels.as_slice() {
                [t] => t.clone(),
                [src, t] => {
                    let snap = c
                        .json(
                            Method::GET,
                            &format!("/v1/repositories/{}/snapshots/{}", enc(repo), enc(snapshot)),
                            None,
                        )
                        .await?;
                    if snap["source_channel"] != src.as_str() {
                        return Err(CliError::new(
                            exit::INVALID,
                            format!("snapshot {snapshot} was not taken from channel {src}"),
                        ));
                    }
                    t.clone()
                }
                _ => {
                    return Err(CliError::new(
                        exit::INVALID,
                        "usage: santa promote REPO [SOURCE] TARGET --snapshot ID",
                    ));
                }
            };
            let dpath = format!(
                "/v1/repositories/{}/channels/{}/draft",
                enc(repo),
                enc(&target)
            );
            let rev = c.json(Method::GET, &dpath, None).await?["revision"].clone();
            let v = c
                .json(
                    Method::POST,
                    &format!(
                        "/v1/repositories/{}/channels/{}/promote",
                        enc(repo),
                        enc(&target)
                    ),
                    Some(serde_json::json!({"snapshot": snapshot, "expected_revision": rev})),
                )
                .await?;
            out(json, &v, |v| {
                format!(
                    "promoted {snapshot} into {}/{} draft (revision {}); publish explicitly",
                    s(&v["repository"]),
                    s(&v["channel"]),
                    s(&v["revision"])
                )
            });
        }
        Cmd::Publish {
            repo,
            channel,
            snapshot,
            refresh,
            idempotency_key,
            expected_revision,
        } => {
            let body = serde_json::json!({"snapshot": snapshot, "refresh": refresh, "idempotency_key": idempotency_key, "expected_publish_revision": expected_revision});
            let v = c
                .json(
                    Method::POST,
                    &format!(
                        "/v1/repositories/{}/channels/{}/publish",
                        enc(repo),
                        enc(channel)
                    ),
                    Some(body),
                )
                .await?;
            out(json, &v, |v| {
                format!(
                    "published {} revision {} ({}), valid until {}",
                    s(&v["publication"]["id"]),
                    s(&v["publication"]["revision"]),
                    s(&v["publication"]["path"]),
                    s(&v["publication"]["valid_until"])
                )
            });
        }
        Cmd::Rollback {
            repo,
            channel,
            snapshot,
            idempotency_key,
        } => {
            let v = c.json(Method::POST, &format!("/v1/repositories/{}/channels/{}/rollback", enc(repo), enc(channel)), Some(serde_json::json!({"snapshot": snapshot, "idempotency_key": idempotency_key}))).await?;
            out(json, &v, |v| {
                format!(
                    "rolled back to {} as new publication {} revision {}",
                    s(&v["publication"]["snapshot"]),
                    s(&v["publication"]["id"]),
                    s(&v["publication"]["revision"])
                )
            });
        }
        Cmd::Publications { repo, channel } => {
            let v = c
                .json(
                    Method::GET,
                    &format!(
                        "/v1/repositories/{}/channels/{}/publications",
                        enc(repo),
                        enc(channel)
                    ),
                    None,
                )
                .await?;
            out(json, &v, |v| {
                let mut rows = vec![vec![
                    "REV".into(),
                    "PUBLICATION".into(),
                    "KIND".into(),
                    "STATE".into(),
                    "SNAPSHOT".into(),
                    "ISSUED".into(),
                    "RETAIN UNTIL".into(),
                ]];
                for p in v["items"].as_array().into_iter().flatten() {
                    rows.push(vec![
                        s(&p["revision"]),
                        s(&p["id"]),
                        s(&p["kind"]),
                        s(&p["state"]),
                        s(&p["snapshot"]),
                        s(&p["issued_at"]),
                        s(&p["retain_until"]),
                    ]);
                }
                print_table(&rows)
            });
        }
        Cmd::Operation { id } => {
            let v = c
                .json(Method::GET, &format!("/v1/operations/{}", enc(id)), None)
                .await?;
            out(json, &v, |v| {
                format!(
                    "{} {} {}{}",
                    s(&v["id"]),
                    s(&v["kind"]),
                    s(&v["state"]),
                    v["error"]
                        .as_str()
                        .map(|e| format!(": {e}"))
                        .unwrap_or_default()
                )
            });
        }
        Cmd::Export {
            publication,
            output,
        } => {
            let meta = c
                .json(
                    Method::POST,
                    &format!("/v1/publications/{}/export", enc(publication)),
                    Some(serde_json::json!({})),
                )
                .await?;
            let n = c
                .download(
                    &format!("/v1/publications/{}/export", enc(publication)),
                    output,
                )
                .await?;
            let (d, len) = crate::fsutil::hash_file(output).map_err(local_err)?;
            if d.prefixed() != s(&meta["sha256"]) || len != n {
                let _ = std::fs::remove_file(output);
                return Err(CliError::new(
                    exit::FAILURE,
                    "downloaded bundle does not match the server's digest",
                ));
            }
            let v = serde_json::json!({"output": output.display().to_string(), "sha256": d.prefixed(), "size": len, "publication": publication});
            out(json, &v, |v| {
                format!(
                    "wrote {} ({} bytes, {})",
                    s(&v["output"]),
                    s(&v["size"]),
                    s(&v["sha256"])
                )
            });
        }
        Cmd::Gc(g) => match g {
            GcCmd::Plan => {
                let v = c
                    .json(Method::POST, "/v1/gc/plan", Some(serde_json::json!({})))
                    .await?;
                out(json, &v, |v| {
                    let mut t = format!(
                        "plan {}: {} items, {} reclaimable bytes",
                        s(&v["id"]),
                        v["items"].as_array().map(|a| a.len()).unwrap_or(0),
                        s(&v["reclaimable_bytes"])
                    );
                    for i in v["items"].as_array().into_iter().flatten() {
                        t.push_str(&format!(
                            "\n  {} {}",
                            s(&i["kind"]),
                            if i["sha256"].is_string() {
                                s(&i["sha256"])
                            } else {
                                s(&i["publication"])
                            }
                        ));
                    }
                    t
                });
            }
            GcCmd::Apply { plan, yes } => {
                if !yes {
                    return Err(CliError::new(
                        exit::INVALID,
                        "refusing to apply without --yes",
                    ));
                }
                let v = c
                    .json(
                        Method::POST,
                        "/v1/gc/apply",
                        Some(serde_json::json!({"plan": plan, "confirm": true})),
                    )
                    .await?;
                out(json, &v, |v| {
                    format!(
                        "deleted {} items, reclaimed {} bytes ({} skipped after revalidation)",
                        s(&v["deleted"]),
                        s(&v["reclaimed_bytes"]),
                        s(&v["skipped_revalidation"])
                    )
                });
            }
        },
        Cmd::Audit { limit, cursor } => {
            let mut q = format!("/v1/audit?limit={limit}");
            if let Some(cu) = cursor {
                q.push_str(&format!("&cursor={}", enc(cu)));
            }
            let v = c.json(Method::GET, &q, None).await?;
            out(json, &v, |v| {
                let mut rows = vec![vec![
                    "TIME".into(),
                    "ACTOR".into(),
                    "ACTION".into(),
                    "TARGET".into(),
                    "RESULT".into(),
                ]];
                for a in v["items"].as_array().into_iter().flatten() {
                    rows.push(vec![
                        s(&a["time"]),
                        s(&a["actor"]),
                        s(&a["action"]),
                        s(&a["target"]),
                        s(&a["result"]),
                    ]);
                }
                print_table(&rows)
            });
        }
        _ => return Err(CliError::new(exit::INVALID, "unsupported command")),
    }
    Ok(())
}
