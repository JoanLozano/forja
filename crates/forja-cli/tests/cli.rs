//! Pruebas de integracion: ejecutan el binario `forja` real contra carpetas
//! temporales. No usan la red, el llavero ni las carpetas reales del usuario.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

struct Env {
    config: TempDir,
    data: TempDir,
}

impl Env {
    fn new() -> Self {
        Self {
            config: tempfile::tempdir().unwrap(),
            data: tempfile::tempdir().unwrap(),
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_forja"))
            .args(args)
            .env("FORJA_CONFIG_DIR", self.config.path())
            .env("FORJA_DATA_DIR", self.data.path())
            .env_remove("FORJA_QUIET")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }
}

fn text(out: &[u8]) -> String {
    String::from_utf8_lossy(out).into_owned()
}

fn repo(files: &[(&str, &str)]) -> TempDir {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join(".git")).unwrap();
    for (name, body) in files {
        fs::write(tmp.path().join(name), body).unwrap();
    }
    tmp
}

fn json(s: &str) -> serde_json::Value {
    serde_json::from_str(s).unwrap_or_else(|e| panic!("JSON invalido ({e}): {s}"))
}

#[test]
fn version_reports_cli_and_core() {
    let out = Env::new().ok(&["version"]);
    assert!(
        out.starts_with("forja ") && out.contains("(nucleo "),
        "{out}"
    );
}

#[test]
fn help_lists_every_command_with_examples() {
    let out = Env::new().ok(&["--help"]);
    for cmd in ["account", "clone", "toolchain", "repos", "ports"] {
        assert!(out.contains(cmd), "falta {cmd}");
    }
    assert!(Env::new().ok(&["clone", "--help"]).contains("Ejemplos:"));
}

#[test]
fn account_list_is_empty_in_plain_and_json() {
    let env = Env::new();
    assert!(env.ok(&["account", "list"]).contains("No hay cuentas"));
    assert_eq!(
        json(&env.ok(&["account", "list", "--json"])),
        serde_json::json!([])
    );
}

#[test]
fn unknown_account_fails_with_exit_code_1_and_stderr() {
    let out = Env::new().run(&["account", "use", "nadie"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).starts_with("error:"));
    assert_eq!(out.stdout.len(), 0);
}

#[test]
fn usage_errors_exit_with_code_2() {
    let env = Env::new();
    assert_eq!(
        env.run(&["clone", "a/b", "--install", "--no-install"])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(env.run(&["no-existe"]).status.code(), Some(2));
}

#[test]
fn clone_rejects_malformed_repo_names_before_any_network() {
    let env = Env::new();
    for bad in ["solo-nombre", "a/b/c", "/repo", "owner/"] {
        let out = env.run(&["clone", bad]);
        assert_eq!(out.status.code(), Some(1), "{bad}");
        assert!(
            text(&out.stderr).contains("dueño/repo"),
            "{bad}: {}",
            text(&out.stderr)
        );
    }
}

#[test]
fn resolve_json_reads_nvmrc_and_package_manager() {
    let env = Env::new();
    let r = repo(&[
        (".nvmrc", "20\n"),
        ("package.json", r#"{"packageManager":"pnpm@10.4.1"}"#),
    ]);
    let v = json(&env.ok(&["toolchain", "resolve", r.path().to_str().unwrap(), "--json"]));
    assert_eq!(v["node"]["requested"], "20");
    assert_eq!(v["node"]["installed"], false);
    assert_eq!(v["node"]["version"], serde_json::Value::Null);
    assert_eq!(v["package_manager"]["name"], "pnpm");
    assert_eq!(v["package_manager"]["version"], "10.4.1");
    assert_eq!(v["pnpm"]["requested"], "v10.4.1");
}

#[test]
fn resolve_falls_back_to_lts_and_reads_engines() {
    let env = Env::new();
    let none = repo(&[]);
    let v = json(&env.ok(&[
        "toolchain",
        "resolve",
        none.path().to_str().unwrap(),
        "--json",
    ]));
    assert_eq!(v["node"]["requested"], "lts/*");

    let engines = repo(&[("package.json", r#"{"engines":{"node":">=22 <23"}}"#)]);
    let out = env.ok(&["toolchain", "resolve", engines.path().to_str().unwrap()]);
    assert!(out.contains(">=22 <23"), "{out}");
}

#[test]
fn unreadable_version_file_is_an_error_not_a_silent_fallback() {
    let env = Env::new();
    let r = repo(&[(".nvmrc", "system\n")]);
    let out = env.run(&["toolchain", "resolve", r.path().to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn pin_applies_only_when_repo_declares_nothing_and_unpin_removes_it() {
    let env = Env::new();
    let free = repo(&[]);
    let p = free.path().to_str().unwrap();
    env.ok(&["toolchain", "node", "pin", "18", "--dir", p]);
    let v = json(&env.ok(&["toolchain", "resolve", p, "--json"]));
    assert_eq!(v["node"]["requested"], "18");
    assert!(
        fs::read_dir(free.path())
            .unwrap()
            .all(|e| e.unwrap().file_name() == ".git"),
        "el repo no se toca"
    );

    let declared = repo(&[(".nvmrc", "20")]);
    let d = declared.path().to_str().unwrap();
    env.ok(&["toolchain", "node", "pin", "18", "--dir", d]);
    assert_eq!(
        json(&env.ok(&["toolchain", "resolve", d, "--json"]))["node"]["requested"],
        "20"
    );

    assert!(
        env.ok(&["toolchain", "node", "unpin", "--dir", p])
            .contains("quitada")
    );
    assert_eq!(
        json(&env.ok(&["toolchain", "resolve", p, "--json"]))["node"]["requested"],
        "lts/*"
    );
}

#[test]
fn default_node_and_pnpm_are_saved_in_user_config_only() {
    let env = Env::new();
    env.ok(&["toolchain", "node", "default", "22"]);
    env.ok(&["toolchain", "pnpm", "default", "10"]);
    let cfg = fs::read_to_string(env.config.path().join("toolchain.toml")).unwrap();
    assert!(
        cfg.contains("default_node") && cfg.contains("default_pnpm"),
        "{cfg}"
    );
    let free = repo(&[]);
    let v = json(&env.ok(&[
        "toolchain",
        "resolve",
        free.path().to_str().unwrap(),
        "--json",
    ]));
    assert_eq!(v["node"]["requested"], "22");
    assert_eq!(v["pnpm"]["requested"], "10");
    assert!(!env.data.path().join("toolchain.toml").exists());
}

#[test]
fn bad_versions_are_rejected_with_a_clear_message() {
    let env = Env::new();
    for args in [
        ["toolchain", "node", "install", "../x"],
        ["toolchain", "pnpm", "install", "latest; rm"],
        ["toolchain", "pnpm", "default", "???"],
    ] {
        let out = env.run(&args);
        assert!(!out.status.success(), "{args:?}");
        assert_ne!(text(&out.stderr), "");
    }
}

#[test]
fn pnpm_store_requires_an_absolute_path_and_is_reported_back() {
    let env = Env::new();
    assert!(
        env.ok(&["toolchain", "pnpm", "store"])
            .contains("Sin store configurado")
    );
    let out = env.run(&["toolchain", "pnpm", "store", "relativa/x"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("absoluta"));

    let abs = env.data.path().join("mi-store");
    env.ok(&["toolchain", "pnpm", "store", abs.to_str().unwrap()]);
    assert!(env.ok(&["toolchain", "pnpm", "store"]).contains("mi-store"));
}

#[test]
fn empty_toolchain_lists_hint_how_to_install() {
    let env = Env::new();
    assert!(
        env.ok(&["toolchain", "node", "list"])
            .contains("node install")
    );
    assert!(
        env.ok(&["toolchain", "pnpm", "list"])
            .contains("pnpm install")
    );
}

#[test]
fn removing_a_missing_version_fails() {
    let env = Env::new();
    assert!(
        !env.run(&["toolchain", "node", "remove", "22.11.0"])
            .status
            .success()
    );
    assert!(
        !env.run(&["toolchain", "pnpm", "remove", "10.4.1"])
            .status
            .success()
    );
}

#[test]
fn shims_install_needs_forja_shim_next_to_the_binary_or_creates_all_four() {
    let env = Env::new();
    let out = env.run(&["toolchain", "shims", "install"]);
    // En `cargo test` el binario forja-shim puede o no estar compilado junto a `forja`.
    if out.status.success() {
        let dir = env.data.path().join("shims");
        for name in ["node", "npm", "npx", "pnpm"] {
            let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
            assert!(Path::new(&dir).join(file).is_file(), "falta el shim {name}");
        }
    } else {
        assert!(text(&out.stderr).contains("forja-shim"));
    }
}

#[test]
fn ports_lists_a_listener_with_its_pid_in_json() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let out = json(&Env::new().ok(&["ports", "--port", &port, "--json"]));
    let entries = out.as_array().unwrap();
    assert!(
        entries
            .iter()
            .any(|e| e["pid"] == std::process::id() && e["protocol"] == "tcp"),
        "{out}"
    );
    let plain = Env::new().ok(&["ports", "--port", &port]);
    assert!(plain.contains("PUERTO") && plain.contains(&port), "{plain}");
}

#[test]
fn ports_kill_refuses_a_parent_and_a_free_port() {
    // El proceso de pruebas es el padre de `forja`: debe negarse a cerrarlo.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let out = Env::new().run(&["ports", "kill", &port, "--yes"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("padre"), "{}", text(&out.stderr));

    drop(listener);
    let out = Env::new().run(&["ports", "kill", &port, "--yes"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("nadie escucha"),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn ports_kill_without_confirmation_closes_nothing() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    // stdin vacio = respuesta por defecto (No).
    let out = Env::new().ok(&["ports", "kill", &port]);
    assert!(out.contains("No se cerro nada"), "{out}");
}

#[test]
fn agent_status_without_adapter_is_not_ready() {
    let env = Env::new();
    let value = json(&env.ok(&["agent", "status", "--json"]));
    assert_eq!(value["ready"], false);
    assert_eq!(value["adapter"]["installed"], false);
    assert_eq!(
        value["adapter"]["package"],
        "@agentclientprotocol/claude-agent-acp"
    );
    assert!(value["node"].is_null());
    assert!(
        value["problem"]
            .as_str()
            .unwrap()
            .contains("forja agent install"),
        "{value}"
    );
}

#[test]
fn agent_install_without_tty_needs_yes() {
    let out = Env::new().run(&["agent", "install"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("--yes"), "{}", text(&out.stderr));
}

#[test]
fn agent_prompt_without_adapter_fails_cleanly() {
    let env = Env::new();
    let repo = repo(&[]);
    let out = env.run(&[
        "agent",
        "prompt",
        "hola",
        "--dir",
        &repo.path().to_string_lossy(),
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("forja agent install"),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn agent_custom_command_takes_over() {
    let env = Env::new();
    fs::write(
        env.config.path().join("agent.toml"),
        "command = \"no-existe-este-agente --acp\"\n",
    )
    .unwrap();
    let value = json(&env.ok(&["agent", "status", "--json"]));
    assert_eq!(value["custom_command"], "no-existe-este-agente --acp");
    assert_eq!(value["ready"], true);

    let repo = repo(&[]);
    let out = env.run(&[
        "agent",
        "prompt",
        "hola",
        "--dir",
        &repo.path().to_string_lossy(),
    ]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stdout));
}

#[test]
fn agent_login_without_adapter_or_with_custom_command_fails() {
    let env = Env::new();
    let out = env.run(&["agent", "login"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("forja agent install"),
        "{}",
        text(&out.stderr)
    );

    fs::write(
        env.config.path().join("agent.toml"),
        "command = \"otro --acp\"\n",
    )
    .unwrap();
    let out = env.run(&["agent", "login"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("comando propio"),
        "{}",
        text(&out.stderr)
    );
}
