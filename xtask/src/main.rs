//! The logic behind `just setup`, `just check` and `just test`.
//! Prints nothing on success, and the output of the failed command on failure.
//! Has no dependencies, so that it builds fast.

use std::{
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

type Result<T> = std::result::Result<T, String>;

const FIRST_PORT: u16 = 4100;
const PORT_COUNT: u16 = 900;

/// Set this to use an existing Postgres instead of the one in `compose.yaml`.
const POSTGRES_VARIABLE: &str = "POLDER_DEV_POSTGRES";
const COMPOSE_POSTGRES: &str = "postgres://polder:polder@127.0.0.1:54329";

fn main() -> ExitCode {
    let task = std::env::args().nth(1).unwrap_or_default();
    let result = match task.as_str() {
        "setup" => setup(),
        "check" => check(),
        "test" => cargo(&["test", "--workspace", "--locked", "--quiet"]),
        _ => Err("usage: cargo run -p xtask -- <setup|check|test>".to_owned()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn check() -> Result<()> {
    cargo(&["fmt", "--all", "--check"])?;
    cargo(&[
        "clippy",
        "--workspace",
        "--all-targets",
        "--locked",
        "--quiet",
        "--",
        "--deny",
        "warnings",
    ])
}

fn setup() -> Result<()> {
    let root = root()?;
    let postgres = Postgres::start()?;

    let database = database_name(&root);
    let exists = postgres.query(&format!(
        "SELECT 1 FROM pg_database WHERE datname = '{database}'"
    ))?;
    if exists.trim().is_empty() {
        postgres.query(&format!("CREATE DATABASE {database}"))?;
    }

    let env_file = root.join(".env");
    let old = if env_file.exists() {
        fs::read_to_string(&env_file)
            .map_err(|error| format!("cannot read {}: {error}", env_file.display()))?
    } else {
        format!("LISTEN_ADDR=127.0.0.1:{}\n", pick_port(&root)?)
    };
    let new = with_database_url(&old, &format!("{}/{database}", postgres.url()));
    fs::write(&env_file, new)
        .map_err(|error| format!("cannot write {}: {error}", env_file.display()))
}

/// Sets `DATABASE_URL` and keeps every other line.
fn with_database_url(env: &str, url: &str) -> String {
    let mut result = format!("DATABASE_URL={url}\n");
    for line in env.lines().filter(|l| !l.starts_with("DATABASE_URL=")) {
        result.push_str(line);
        result.push('\n');
    }
    result
}

/// The server that holds the development databases.
enum Postgres {
    Compose,
    Existing(String),
}

impl Postgres {
    fn start() -> Result<Self> {
        match std::env::var(POSTGRES_VARIABLE) {
            Ok(url) if !url.is_empty() => Ok(Self::Existing(url.trim_end_matches('/').to_owned())),
            _ => {
                docker(&["up", "--detach", "--wait"]).map_err(|error| {
                    format!(
                        "{error}\nIs Docker running? To use an existing Postgres, set \
                         {POSTGRES_VARIABLE}. See README.md."
                    )
                })?;
                Ok(Self::Compose)
            }
        }
    }

    /// Without a database name or a slash at the end.
    fn url(&self) -> &str {
        match self {
            Self::Compose => COMPOSE_POSTGRES,
            Self::Existing(url) => url,
        }
    }

    fn query(&self, sql: &str) -> Result<String> {
        let options = ["-w", "-v", "ON_ERROR_STOP=1", "-tAc", sql];
        match self {
            Self::Compose => {
                let mut args = vec!["exec", "-T", "postgres", "psql", "-U", "polder"];
                args.extend(options);
                docker(&args)
            }
            Self::Existing(url) => run(Command::new("psql")
                .arg(format!("{url}/postgres"))
                .args(options))
            // The URL can hold a password.
            .map_err(|error| error.replace(url.as_str(), POSTGRES_VARIABLE)),
        }
    }
}

/// The worktree this was started from.
fn root() -> Result<PathBuf> {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").map_err(|_| "run this through cargo")?;
    let root = Path::new(&manifest).parent().ok_or("no workspace root")?;
    Ok(root.to_owned())
}

/// A readable name that is unique per path and safe to use in SQL.
fn database_name(root: &Path) -> String {
    let folder: String = root
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .take(30)
        .collect();
    format!("polder_{folder}_{:016x}", hash(root))
}

/// Starts from a port based on the path, then skips ports that are in use now
/// or belong to another worktree.
fn pick_port(root: &Path) -> Result<u16> {
    let taken = other_worktree_ports()?;
    let start = (hash(root) % u64::from(PORT_COUNT)) as u16;
    (0..PORT_COUNT)
        .map(|step| FIRST_PORT + (start + step) % PORT_COUNT)
        .find(|port| !taken.contains(port) && TcpListener::bind(("127.0.0.1", *port)).is_ok())
        .ok_or_else(|| "no free port found".to_owned())
}

fn other_worktree_ports() -> Result<Vec<u16>> {
    let list = run(Command::new("git").args(["worktree", "list", "--porcelain"]))?;
    Ok(list
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .filter_map(|path| fs::read_to_string(Path::new(path).join(".env")).ok())
        .filter_map(|env| port_in(&env))
        .collect())
}

fn port_in(env: &str) -> Option<u16> {
    env.lines()
        .find_map(|line| line.strip_prefix("LISTEN_ADDR="))
        .and_then(|address| address.rsplit(':').next())
        .and_then(|port| port.trim().parse().ok())
}

/// FNV-1a: small, and the same in every Rust version, unlike the standard hasher.
fn hash(path: &Path) -> u64 {
    path.to_string_lossy()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

fn cargo(args: &[&str]) -> Result<()> {
    run(Command::new("cargo").args(args)).map(drop)
}

fn docker(args: &[&str]) -> Result<String> {
    run(Command::new("docker").arg("compose").args(args))
}

/// Runs a command in the workspace root and returns its standard output.
fn run(command: &mut Command) -> Result<String> {
    let name = format!("{command:?}");
    let output = command
        .current_dir(root()?)
        .output()
        .map_err(|error| format!("cannot run {name}: {error}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    if output.status.success() {
        return Ok(stdout);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(format!("{stdout}{stderr}\nfailed: {name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn database_name_is_safe_and_fits_postgres() {
        let name = database_name(Path::new(
            "/home/Tim & Co/My \"odd\"; folder with a long name",
        ));
        assert!(name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
        assert!(name.len() <= 63);
    }

    #[test]
    fn worktrees_with_the_same_folder_name_get_their_own_database() {
        assert_ne!(
            database_name(Path::new("/a/suite")),
            database_name(Path::new("/b/suite"))
        );
    }

    #[test]
    fn changes_only_the_database_url() {
        let env = "DATABASE_URL=old\nLISTEN_ADDR=127.0.0.1:4321\nRUST_LOG=debug\n";
        assert_eq!(
            with_database_url(env, "new"),
            "DATABASE_URL=new\nLISTEN_ADDR=127.0.0.1:4321\nRUST_LOG=debug\n"
        );
    }

    #[test]
    fn errors_do_not_show_the_postgres_password() {
        // Nothing listens on port 1, and psql may not be installed. Both must fail safely.
        let postgres = Postgres::Existing("postgres://polder:hunter2@127.0.0.1:1".to_owned());
        let error = postgres.query("SELECT 1").unwrap_err();
        assert!(!error.contains("hunter2"), "{error}");
    }

    #[test]
    fn reads_the_port_from_an_env_file() {
        let env = "DATABASE_URL=postgres://x:1/y\nLISTEN_ADDR=127.0.0.1:4321\n";
        assert_eq!(port_in(env), Some(4321));
        assert_eq!(port_in("DATABASE_URL=x"), None);
    }
}
