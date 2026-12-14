//! Pruebas de integracion de los shims con un Node falso.
//!
//! Sin arnes de pruebas (`harness = false`): este mismo ejecutable se copia como el
//! `node` de cada version instalada. Si lo lanzan con ese nombre, hace de Node falso:
//! imprime sus argumentos y su entorno, y sale con el codigo de `FAKE_NODE_EXIT`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use forja_core::toolchain::node::Platform;

fn main() {
    let exe = std::env::current_exe().unwrap();
    if exe.file_stem().and_then(|s| s.to_str()) == Some("node") {
        fake_node();
    }
    let tests: &[(&str, fn())] = &[
        (
            "node_runs_the_version_the_repo_declares",
            node_runs_declared_version,
        ),
        ("exit_code_and_args_are_propagated", exit_code_and_args),
        ("missing_version_fails_with_install_hint", missing_version),
        ("unreadable_version_file_fails", unreadable_version),
        ("pnpm_runs_under_node_with_store_env", pnpm_with_store),
        ("pnpm_not_installed_fails_with_install_hint", pnpm_missing),
        ("unknown_shim_name_is_refused", unknown_name),
    ];
    for (name, test) in tests {
        print!("test {name} ... ");
        test();
        println!("ok");
    }
    println!("\ntest result: ok. {} passed", tests.len());
}

fn fake_node() -> ! {
    let args: Vec<String> = std::env::args().skip(1).collect();
    println!("FAKE_NODE args={}", args.join("|"));
    println!(
        "FAKE_NODE store={}",
        std::env::var("npm_config_store_dir").unwrap_or_default()
    );
    println!(
        "FAKE_NODE self={}",
        std::env::current_exe().unwrap().display()
    );
    let code = std::env::var("FAKE_NODE_EXIT")
        .ok()
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    std::process::exit(code);
}

struct Sandbox {
    _tmp: tempfile::TempDir,
    config: PathBuf,
    data: PathBuf,
    shims: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let sb = Self {
            config: tmp.path().join("config"),
            data: tmp.path().join("data"),
            shims: tmp.path().join("shims"),
            _tmp: tmp,
        };
        for d in [&sb.config, &sb.data, &sb.shims] {
            fs::create_dir_all(d).unwrap();
        }
        let shim = Path::new(env!("CARGO_BIN_EXE_forja-shim"));
        for name in ["node", "npm", "npx", "pnpm", "yarn"] {
            fs::copy(
                shim,
                sb.shims
                    .join(format!("{name}{}", std::env::consts::EXE_SUFFIX)),
            )
            .unwrap();
        }
        sb
    }

    /// Instala un "Node" falso: una copia de este ejecutable.
    fn install_node(&self, version: &str, lts: &str) -> PathBuf {
        let dir = self.data.join("toolchains/node").join(version);
        let bin = dir.join(Platform::current().unwrap().node_binary());
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::copy(std::env::current_exe().unwrap(), &bin).unwrap();
        fs::write(dir.join(".forja.json"), format!(r#"{{"lts":"{lts}"}}"#)).unwrap();
        bin
    }

    fn install_pnpm(&self, version: &str) -> PathBuf {
        let script = self
            .data
            .join("toolchains/pnpm")
            .join(version)
            .join("bin/pnpm.cjs");
        fs::create_dir_all(script.parent().unwrap()).unwrap();
        fs::write(&script, "x").unwrap();
        script
    }

    fn run(&self, shim: &str, cwd: &Path, args: &[&str], exit: Option<i32>) -> Output {
        let mut cmd = Command::new(
            self.shims
                .join(format!("{shim}{}", std::env::consts::EXE_SUFFIX)),
        );
        cmd.args(args)
            .current_dir(cwd)
            .env("FORJA_CONFIG_DIR", &self.config)
            .env("FORJA_DATA_DIR", &self.data)
            .env("FORJA_QUIET", "1");
        if let Some(code) = exit {
            cmd.env("FAKE_NODE_EXIT", code.to_string());
        }
        cmd.output().unwrap()
    }
}

fn repo(files: &[(&str, &str)]) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join(".git")).unwrap();
    for (name, body) in files {
        fs::write(tmp.path().join(name), body).unwrap();
    }
    tmp
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn node_runs_declared_version() {
    let sb = Sandbox::new();
    sb.install_node("v20.18.0", "iron");
    sb.install_node("v22.11.0", "jod");
    let r = repo(&[(".nvmrc", "20")]);
    let o = sb.run("node", r.path(), &["--version"], None);
    assert!(o.status.success(), "{}", err(&o));
    assert!(out(&o).contains("v20.18.0"), "debia usar v20: {}", out(&o));
    assert!(out(&o).contains("args=--version"));

    let lts = repo(&[]);
    assert!(
        out(&sb.run("node", lts.path(), &[], None)).contains("v22.11.0"),
        "sin declaracion usa la LTS"
    );
}

fn exit_code_and_args() {
    let sb = Sandbox::new();
    sb.install_node("v22.11.0", "jod");
    let r = repo(&[]);
    let o = sb.run(
        "node",
        r.path(),
        &["-e", "con espacios", "--flag=1"],
        Some(7),
    );
    assert_eq!(o.status.code(), Some(7));
    assert!(
        out(&o).contains("args=-e|con espacios|--flag=1"),
        "{}",
        out(&o)
    );
}

fn missing_version() {
    let sb = Sandbox::new();
    sb.install_node("v22.11.0", "jod");
    let r = repo(&[(".nvmrc", "18")]);
    let o = sb.run("node", r.path(), &[], None);
    assert_eq!(o.status.code(), Some(1));
    assert!(
        err(&o).contains("forja toolchain node install"),
        "{}",
        err(&o)
    );
    assert_eq!(out(&o).len(), 0, "no debe ejecutar ningun Node");
}

fn unreadable_version() {
    let sb = Sandbox::new();
    sb.install_node("v22.11.0", "jod");
    let r = repo(&[(".nvmrc", "system")]);
    let o = sb.run("node", r.path(), &[], None);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(out(&o).len(), 0);
}

fn pnpm_with_store() {
    let sb = Sandbox::new();
    sb.install_node("v20.18.0", "iron");
    sb.install_node("v22.11.0", "jod");
    let script = sb.install_pnpm("v10.4.1");
    sb.install_pnpm("v10.34.10");
    let store = sb.data.join("mi-store");
    fs::write(
        sb.config.join("toolchain.toml"),
        format!("pnpm_store = {:?}\n", store.to_str().unwrap()),
    )
    .unwrap();
    let r = repo(&[
        (".nvmrc", "20"),
        ("package.json", r#"{"packageManager":"pnpm@10.4.1"}"#),
    ]);
    let o = sb.run("pnpm", r.path(), &["install"], None);
    assert!(o.status.success(), "{}", err(&o));
    // Las barras se normalizan: Windows mezcla `\\` y `/` al unir rutas.
    let norm = |s: String| s.replace('/', "\\");
    let text = norm(out(&o));
    assert!(text.contains("v20.18.0"), "Node del proyecto: {text}");
    let args = format!("args={}|install", norm(script.display().to_string()));
    assert!(text.contains(&args), "{text}");
    let store_line = format!("store={}", norm(store.display().to_string()));
    assert!(text.contains(&store_line), "{text}");
}

fn pnpm_missing() {
    let sb = Sandbox::new();
    sb.install_node("v22.11.0", "jod");
    sb.install_pnpm("v10.4.1");
    let r = repo(&[("package.json", r#"{"packageManager":"pnpm@9.0.0"}"#)]);
    let o = sb.run("pnpm", r.path(), &[], None);
    assert_eq!(o.status.code(), Some(1));
    assert!(
        err(&o).contains("forja toolchain pnpm install \"9.0.0\""),
        "{}",
        err(&o)
    );
    assert_eq!(out(&o).len(), 0);
}

fn unknown_name() {
    let sb = Sandbox::new();
    let r = repo(&[]);
    let o = sb.run("yarn", r.path(), &[], None);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("no es un shim de Forja"), "{}", err(&o));
}
