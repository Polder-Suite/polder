//! The logic behind the `just` commands. All except `run` print nothing on success, and the output of the failed command on failure.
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

struct Product {
    name: &'static str,
    /// For its variables in `.env`.
    prefix: &'static str,
    database_suffix: &'static str,
}

const PRODUCTS: [Product; 5] = [
    Product {
        name: "on-call",
        prefix: "",
        database_suffix: "",
    },
    Product {
        name: "catalog",
        prefix: "CATALOG_",
        database_suffix: "_catalog",
    },
    Product {
        name: "work",
        prefix: "WORK_",
        database_suffix: "_work",
    },
    Product {
        name: "docs",
        prefix: "DOCS_",
        database_suffix: "_docs",
    },
    Product {
        name: "hub",
        prefix: "HUB_",
        database_suffix: "_hub",
    },
];

/// The program that runs every product.
const SUITE: &str = "suite";
const SUITE_PREFIX: &str = "SUITE_";

/// Set this to use an existing Postgres instead of the one in `compose.yaml`.
const POSTGRES_VARIABLE: &str = "POLDER_DEV_POSTGRES";
const COMPOSE_POSTGRES: &str = "postgres://polder:polder@127.0.0.1:54329";

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let result = match arguments.first().map(String::as_str) {
        Some("setup") => setup(),
        Some("check") => check(),
        Some("run") if arguments.len() > 1 => run_product(&arguments[1], &arguments[2..]),
        Some("test") => test(),
        _ => Err("usage: cargo run -p xtask -- <setup|check|test|run PRODUCT>".to_owned()),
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
    ])?;
    bun(&["run", "typecheck"])
}

/// The screens come first, so that they are there for tests of the server.
fn test() -> Result<()> {
    bun(&["run", "build"])?;
    // `run`, because `bun test` is the test runner of Bun itself.
    bun(&["run", "test"])?;
    cargo(&["test", "--workspace", "--locked", "--quiet"])
}

fn setup() -> Result<()> {
    let root = root()?;
    let postgres = Postgres::start()?;
    let env_file = root.join(".env");
    let mut env = if env_file.exists() {
        fs::read_to_string(&env_file)
            .map_err(|error| format!("cannot read {}: {error}", env_file.display()))?
    } else {
        String::new()
    };
    let mut taken = other_worktree_ports()?;
    taken.extend(ports_in(&env));
    for product in &PRODUCTS {
        let database = format!("{}{}", database_name(&root), product.database_suffix);
        let exists = postgres.query(&format!(
            "SELECT 1 FROM pg_database WHERE datname = '{database}'"
        ))?;
        if exists.trim().is_empty() {
            postgres.query(&format!("CREATE DATABASE {database}"))?;
        }
        let name = format!("{}DATABASE_URL", product.prefix);
        env = with_variable(&env, &name, &format!("{}/{database}", postgres.url()));
        let name = format!("{}LISTEN_ADDR", product.prefix);
        if variable(&env, &name).is_none() {
            let port = pick_port(&root, &taken)?;
            taken.push(port);
            env = with_variable(&env, &name, &format!("127.0.0.1:{port}"));
        }
    }
    // Every product in one program, on its own port and with the databases above.
    let name = format!("{SUITE_PREFIX}LISTEN_ADDR");
    if variable(&env, &name).is_none() {
        let port = pick_port(&root, &taken)?;
        env = with_variable(&env, &name, &format!("127.0.0.1:{port}"));
    }
    // Hub and the products know each other by it. A random one from Postgres, so that
    // xtask needs no dependency. What is set stays.
    if variable(&env, "SUITE_SECRET").is_none_or(str::is_empty) {
        let secret = postgres
            .query("SELECT replace(gen_random_uuid()::text || gen_random_uuid()::text, '-', '')")?;
        env = with_variable(&env, "SUITE_SECRET", secret.trim());
    }
    // In development anybody may make an organisation in Hub. What is set stays.
    if variable(&env, "HUB_OPEN_SIGN_UP").is_none() {
        env = with_variable(&env, "HUB_OPEN_SIGN_UP", "true");
    }
    env = with_fake_github(&env);
    fs::write(&env_file, env)
        .map_err(|error| format!("cannot write {}: {error}", env_file.display()))?;
    run_bun(&["install", "--frozen-lockfile"])
}

/// Hub does not start without an OAuth app at GitHub. Fake values are enough to start it,
/// and GitHub refuses them. What is set stays.
fn with_fake_github(env: &str) -> String {
    let names = ["HUB_GITHUB_CLIENT_ID", "HUB_GITHUB_CLIENT_SECRET"];
    let is_set = |name: &&str| variable(env, name).is_some_and(|value| !value.is_empty());
    // With another provider, Hub refuses to start with these too.
    if names.iter().any(is_set) || is_set(&"HUB_OIDC_ISSUER") {
        return env.to_owned();
    }
    let address = variable(env, "HUB_LISTEN_ADDR").unwrap_or_default();
    let comment = format!(
        "# Fake, so that Hub starts. To log in, make an OAuth app at GitHub with the callback\n\
         # http://{address}/github and put its client ID and secret here. See README.md.\n"
    );
    let env = with_variable(&(env.to_owned() + &comment), names[0], "fake-client-id");
    with_variable(&env, names[1], "fake-client-secret")
}

/// Starts a product with its own database and port, and shows its output.
fn run_product(name: &str, arguments: &[String]) -> Result<()> {
    if name == SUITE {
        return run_suite(arguments);
    }
    let product = PRODUCTS
        .iter()
        .find(|product| product.name == name)
        .ok_or_else(|| {
            let names: Vec<&str> = PRODUCTS.iter().map(|product| product.name).collect();
            let names = names.join(" or ");
            format!("there is no product {name:?}, use {names} or {SUITE}")
        })?;
    // Without arguments the server starts, and it serves the screens.
    if arguments.is_empty() {
        bun(&["run", "--filter", &format!("@polder/{name}"), "build"])?;
    }
    let mut command = Command::new("cargo");
    command
        .args(["run", "--quiet", "--locked", "--package"])
        .arg(format!("polder-{name}"))
        .arg("--")
        .args(arguments);
    // Passed on as it is, like the rest of the environment.
    if std::env::var_os("SUITE_SECRET").is_none() {
        return Err("SUITE_SECRET is not set, run `just setup` first".to_owned());
    }
    for variable in ["DATABASE_URL", "LISTEN_ADDR"] {
        let source = format!("{}{variable}", product.prefix);
        let value = std::env::var(&source)
            .map_err(|_| format!("{source} is not set, run `just setup` first"))?;
        command.env(variable, value);
    }
    if name == "hub" {
        for variable in [
            "OPEN_SIGN_UP",
            "GITHUB_CLIENT_ID",
            "GITHUB_CLIENT_SECRET",
            "OIDC_ISSUER",
            "OIDC_CLIENT_ID",
            "OIDC_CLIENT_SECRET",
            "OIDC_NAME",
            "TERMS_URL",
            "PRIVACY_URL",
        ] {
            if let Ok(value) = std::env::var(format!("HUB_{variable}")) {
                command.env(variable, value);
            }
        }
    }
    for (variable, address) in other_addresses(name, |name| std::env::var(name).ok()) {
        command.env(variable, address);
    }
    run_server(command, name)
}

/// Starts every product in one program, with the databases they have on their own.
fn run_suite(arguments: &[String]) -> Result<()> {
    if arguments.is_empty() {
        bun(&["run", "build"])?;
    }
    let mut command = Command::new("cargo");
    command
        .args([
            "run",
            "--quiet",
            "--locked",
            "--package",
            "polder-suite",
            "--",
        ])
        .args(arguments);
    command.envs(suite_variables(|name| std::env::var(name).ok())?);
    run_server(command, SUITE)
}

/// What the program that runs every product gets, from the variables in `.env`.
fn suite_variables(lookup: impl Fn(&str) -> Option<String>) -> Result<Vec<(String, String)>> {
    let get = |name: &str| lookup(name).ok_or(format!("{name} is not set, run `just setup` first"));
    let address = get(&format!("{SUITE_PREFIX}LISTEN_ADDR"))?;
    let mut variables = vec![
        ("PUBLIC_URL".to_owned(), format!("http://{address}")),
        ("LISTEN_ADDR".to_owned(), address),
    ];
    // `DATABASE_URL` is also the database of On-call here.
    for product in &PRODUCTS {
        let database = get(&format!("{}DATABASE_URL", product.prefix))?;
        let name = product.name.to_uppercase().replace('-', "_");
        variables.push((format!("{name}_DATABASE_URL"), database));
    }
    for name in [
        "OPEN_SIGN_UP",
        "GITHUB_CLIENT_ID",
        "GITHUB_CLIENT_SECRET",
        "OIDC_ISSUER",
        "OIDC_CLIENT_ID",
        "OIDC_CLIENT_SECRET",
        "OIDC_NAME",
        "TERMS_URL",
        "PRIVACY_URL",
    ] {
        if let Some(value) = lookup(&format!("HUB_{name}")) {
            variables.push((name.to_owned(), value));
        }
    }
    Ok(variables)
}

fn run_server(mut command: Command, name: &str) -> Result<()> {
    let status = command
        .status()
        .map_err(|error| format!("cannot run cargo: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("polder-{name} stopped with {status}"))
    }
}

/// Where the menu of a product finds the other ones, such as `CATALOG_URL`.
/// What is already set stays, also when it is empty.
fn other_addresses(
    product: &str,
    lookup: impl Fn(&str) -> Option<String>,
) -> Vec<(String, String)> {
    PRODUCTS
        .iter()
        .filter(|other| other.name != product)
        .filter_map(|other| {
            let variable = format!("{}_URL", other.name.to_uppercase().replace('-', "_"));
            let address = lookup(&format!("{}LISTEN_ADDR", other.prefix))?;
            lookup(&variable)
                .is_none()
                .then(|| (variable, format!("http://{address}")))
        })
        .collect()
}

fn variable<'a>(env: &'a str, name: &str) -> Option<&'a str> {
    env.lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
}

/// Sets one variable and keeps every other line.
fn with_variable(env: &str, name: &str, value: &str) -> String {
    let new = format!("{name}={value}");
    let mut lines: Vec<&str> = env.lines().collect();
    match lines.iter_mut().find(|line| variable(line, name).is_some()) {
        Some(line) => *line = &new,
        None => lines.push(&new),
    }
    lines.join("\n") + "\n"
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
fn pick_port(root: &Path, taken: &[u16]) -> Result<u16> {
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
        .flat_map(|env| ports_in(&env))
        .collect())
}

fn ports_in(env: &str) -> Vec<u16> {
    env.lines()
        .filter_map(|line| line.split_once("LISTEN_ADDR="))
        .filter_map(|(_, address)| address.rsplit(':').next())
        .filter_map(|port| port.trim().parse().ok())
        .collect()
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

/// Runs a Bun command in `web`, after `just setup` installed the packages there.
fn bun(args: &[&str]) -> Result<()> {
    if !root()?.join("web/node_modules").is_dir() {
        return Err("the web packages are missing, run `just setup` first".to_owned());
    }
    run_bun(args)
}

fn run_bun(args: &[&str]) -> Result<()> {
    Command::new("bun")
        .arg("--version")
        .output()
        .map_err(|error| {
            format!(
                "cannot run bun: {error}\nThe screens need Bun 1.5 or newer, from https://bun.sh"
            )
        })?;
    run_in(&root()?.join("web"), Command::new("bun").args(args)).map(drop)
}

/// Runs a command in the workspace root and returns its standard output.
fn run(command: &mut Command) -> Result<String> {
    run_in(&root()?, command)
}

fn run_in(directory: &Path, command: &mut Command) -> Result<String> {
    let name = format!("{command:?}");
    let output = command
        .current_dir(directory)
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
    fn changes_only_one_variable() {
        let env = "CATALOG_DATABASE_URL=x\nDATABASE_URL=old\nRUST_LOG=debug\n";
        assert_eq!(
            with_variable(env, "DATABASE_URL", "new"),
            "CATALOG_DATABASE_URL=x\nDATABASE_URL=new\nRUST_LOG=debug\n"
        );
        assert_eq!(with_variable("", "A", "1"), "A=1\n");
    }

    #[test]
    fn hub_gets_fake_github_settings_only_when_there_are_none() {
        let env = with_fake_github("HUB_LISTEN_ADDR=127.0.0.1:4104\n");
        assert!(env.contains("http://127.0.0.1:4104/github"), "{env}");
        assert_eq!(
            variable(&env, "HUB_GITHUB_CLIENT_ID"),
            Some("fake-client-id")
        );
        assert_eq!(with_fake_github(&env), env);
        assert_eq!(ports_in(&env), [4104]);

        let oidc = "HUB_OIDC_ISSUER=https://login.acme.example\n";
        assert_eq!(with_fake_github(oidc), oidc);
        let real = "HUB_GITHUB_CLIENT_ID=an-id\n";
        assert_eq!(with_fake_github(real), real);
    }

    #[test]
    fn a_product_gets_the_addresses_of_the_others() {
        let env = "LISTEN_ADDR=127.0.0.1:4100\nCATALOG_LISTEN_ADDR=127.0.0.1:4101\n";
        let get = |name: &str| variable(env, name).map(str::to_owned);
        let catalog = ("CATALOG_URL".to_owned(), "http://127.0.0.1:4101".to_owned());
        let on_call = ("ON_CALL_URL".to_owned(), "http://127.0.0.1:4100".to_owned());
        assert!(other_addresses("on-call", get).contains(&catalog));
        let others = other_addresses("catalog", get);
        assert!(others.contains(&on_call) && !others.contains(&catalog));

        let env = format!("{env}CATALOG_URL=\n");
        let get = |name: &str| variable(&env, name).map(str::to_owned);
        assert_eq!(other_addresses("on-call", get), []);
    }

    #[test]
    fn the_suite_gets_the_databases_and_github_of_the_products() {
        let mut env = "SUITE_LISTEN_ADDR=127.0.0.1:4200\nHUB_GITHUB_CLIENT_ID=an-id\n".to_owned();
        for product in &PRODUCTS {
            let line = format!("{}DATABASE_URL=db-{}\n", product.prefix, product.name);
            env.push_str(&line);
        }
        let found = suite_variables(|name| variable(&env, name).map(str::to_owned)).unwrap();
        let get = |name: &str| {
            let found = found.iter().find(|(found, _)| found == name);
            found.map(|(_, value)| value.as_str())
        };
        assert_eq!(get("PUBLIC_URL"), Some("http://127.0.0.1:4200"));
        assert_eq!(get("ON_CALL_DATABASE_URL"), Some("db-on-call"));
        assert_eq!(get("HUB_DATABASE_URL"), Some("db-hub"));
        assert_eq!(get("GITHUB_CLIENT_ID"), Some("an-id"));
        assert!(suite_variables(|_| None).is_err());
    }

    #[test]
    fn errors_do_not_show_the_postgres_password() {
        // Nothing listens on port 1, and psql may not be installed. Both must fail safely.
        let postgres = Postgres::Existing("postgres://polder:hunter2@127.0.0.1:1".to_owned());
        let error = postgres.query("SELECT 1").unwrap_err();
        assert!(!error.contains("hunter2"), "{error}");
    }

    #[test]
    fn reads_every_port_from_an_env_file() {
        let env = "DATABASE_URL=postgres://x:1/y\nLISTEN_ADDR=127.0.0.1:4321\n\
                   CATALOG_LISTEN_ADDR=127.0.0.1:4322\n";
        assert_eq!(ports_in(env), [4321, 4322]);
        assert_eq!(ports_in("DATABASE_URL=x"), []);
    }
}
