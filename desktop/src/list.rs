//! The servers someone added, what they are called, and which one is open.

use url::Url;

/// The installation that is there before someone adds their own.
pub const DEFAULT: &str = "https://app.poldersuite.com/";

/// As long as a name in Polder Suite can be.
const LONGEST_NAME: usize = 100;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Server {
    pub address: String,
    /// The organisation someone is signed in to there, as the server last said.
    pub organisation: Option<String>,
    /// What someone called it on this computer. It goes before the organisation.
    pub name: Option<String>,
}

impl Server {
    /// What to call it: the own name, else the organisation, else the host.
    pub fn label(&self) -> String {
        self.called()
            .map_or_else(|| host(&self.address), str::to_owned)
    }

    /// Two letters: the first of the first two words of the name, or the first two of
    /// one word. Without a name, of the host without the usual "app." or "www.".
    pub fn initials(&self) -> String {
        let text = self.called().map_or_else(
            || {
                let host = host(&self.address);
                let short = host
                    .strip_prefix("app.")
                    .or_else(|| host.strip_prefix("www."));
                short.unwrap_or(&host).to_owned()
            },
            str::to_owned,
        );
        let words: Vec<&str> = text
            .split(|c: char| c.is_whitespace() || c == '-')
            .filter(|word| !word.is_empty())
            .collect();
        let letters: String = match words.as_slice() {
            [one] => one.chars().take(2).collect(),
            words => words
                .iter()
                .take(2)
                .filter_map(|word| word.chars().next())
                .collect(),
        };
        letters.to_uppercase()
    }

    fn called(&self) -> Option<&str> {
        self.name.as_deref().or(self.organisation.as_deref())
    }
}

fn host(address: &str) -> String {
    Url::parse(address)
        .ok()
        .and_then(|url| {
            let host = url.host_str()?;
            Some(match url.port() {
                Some(port) => format!("{host}:{port}"),
                None => host.to_owned(),
            })
        })
        .unwrap_or_else(|| address.to_owned())
}

/// A name on one line, or nothing when there is nothing in it. Names come from people
/// and servers, and the file keeps them between tabs on one line.
fn clean(name: &str) -> Option<String> {
    let name: String = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let name: String = name.trim().chars().take(LONGEST_NAME).collect();
    Some(name.trim_end().to_owned()).filter(|name| !name.is_empty())
}

/// Kept as a text file: one server per line, with its address, organisation and own
/// name between tabs. The open one is marked with `*`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Servers {
    pub all: Vec<Server>,
    pub current: Option<String>,
}

impl Servers {
    /// What there is before anything was saved.
    pub fn first_run() -> Self {
        let mut servers = Self::default();
        servers.open(DEFAULT);
        servers
    }

    pub fn read(text: &str) -> Self {
        let mut servers = Self::default();
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            let mut parts = line.split('\t');
            let address = parts.next().unwrap_or_default().trim();
            let address = match address.strip_prefix('*') {
                Some(address) => {
                    servers.open(address);
                    address
                }
                None => {
                    servers.add(address);
                    address
                }
            };
            let organisation = parts.next().unwrap_or_default();
            servers.set_organisation(address, organisation);
            servers.rename(address, parts.next().unwrap_or_default());
        }
        servers
    }

    pub fn write(&self) -> String {
        self.all
            .iter()
            .map(|server| {
                let mark = if self.current.as_ref() == Some(&server.address) {
                    "*"
                } else {
                    ""
                };
                format!(
                    "{mark}{}\t{}\t{}\n",
                    server.address,
                    server.organisation.as_deref().unwrap_or_default(),
                    server.name.as_deref().unwrap_or_default(),
                )
            })
            .collect()
    }

    /// Adds the address if it is new and makes it the open one.
    pub fn open(&mut self, address: &str) {
        self.add(address);
        self.current = Some(address.to_owned());
    }

    /// Removes the address. If it was open, none is.
    pub fn remove(&mut self, address: &str) {
        self.all.retain(|known| known.address != address);
        if self.current.as_deref() == Some(address) {
            self.current = None;
        }
    }

    /// Gives it a name of its own. An empty one takes that name away.
    pub fn rename(&mut self, address: &str, name: &str) {
        if let Some(server) = self.find(address) {
            server.name = clean(name);
        }
    }

    /// Keeps what the server says its organisation is. Returns whether that is news.
    pub fn set_organisation(&mut self, address: &str, organisation: &str) -> bool {
        let organisation = clean(organisation);
        match self.find(address) {
            Some(server) if server.organisation != organisation => {
                server.organisation = organisation;
                true
            }
            _ => false,
        }
    }

    fn find(&mut self, address: &str) -> Option<&mut Server> {
        self.all.iter_mut().find(|known| known.address == address)
    }

    fn add(&mut self, address: &str) {
        if self.find(address).is_none() {
            self.all.push(Server {
                address: address.to_owned(),
                ..Server::default()
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT, Server, Servers};

    fn addresses(servers: &Servers) -> Vec<&str> {
        servers.all.iter().map(|s| s.address.as_str()).collect()
    }

    fn called(organisation: &str, name: &str) -> Server {
        let mut servers = Servers::first_run();
        servers.set_organisation(DEFAULT, organisation);
        servers.rename(DEFAULT, name);
        servers.all.remove(0)
    }

    #[test]
    fn starts_with_the_hosted_installation_open() {
        let servers = Servers::first_run();
        assert_eq!(addresses(&servers), [DEFAULT]);
        assert_eq!(servers.current.as_deref(), Some(DEFAULT));
    }

    #[test]
    fn the_default_can_be_removed_for_good() {
        let mut servers = Servers::first_run();
        servers.remove(DEFAULT);
        assert_eq!(Servers::read(&servers.write()), Servers::default());
    }

    #[test]
    fn keeps_each_server_once_and_in_the_order_added() {
        let mut servers = Servers::default();
        servers.open("https://a.example/");
        servers.open("https://b.example/");
        servers.open("https://a.example/");
        assert_eq!(
            addresses(&servers),
            ["https://a.example/", "https://b.example/"]
        );
        assert_eq!(servers.current.as_deref(), Some("https://a.example/"));
    }

    #[test]
    fn reads_what_it_wrote() {
        let mut servers = Servers::default();
        servers.open("https://a.example/");
        servers.open("https://b.example/");
        assert_eq!(Servers::read(&servers.write()), servers);
    }

    #[test]
    fn removing_the_open_server_leaves_none_open() {
        let mut servers = Servers::read("https://a.example/\n*https://b.example/\n");
        servers.remove("https://b.example/");
        assert_eq!(addresses(&servers), ["https://a.example/"]);
        assert_eq!(servers.current, None);
    }

    #[test]
    fn removing_another_server_keeps_the_open_one() {
        let mut servers = Servers::read("https://a.example/\n*https://b.example/\n");
        servers.remove("https://a.example/");
        assert_eq!(servers.current.as_deref(), Some("https://b.example/"));
    }

    #[test]
    fn the_initials_are_of_the_organisation() {
        assert_eq!(called("Polder Suite", "").initials(), "PS");
        assert_eq!(called("Timo Willemsen", "").initials(), "TW");
        assert_eq!(called("Test", "").initials(), "TE");
        assert_eq!(called("", "").initials(), "PO");
        assert_eq!(called("", "").label(), "app.poldersuite.com");
    }

    #[test]
    fn an_own_name_goes_before_the_organisation_until_it_is_emptied() {
        assert_eq!(called("Acme", "Work things").label(), "Work things");
        assert_eq!(called("Acme", "Work things").initials(), "WT");
        assert_eq!(called("Acme", "  ").label(), "Acme");
    }

    #[test]
    fn a_name_cannot_break_the_file() {
        let mut servers = Servers::first_run();
        servers.set_organisation(DEFAULT, "a\tb\n*https://evil.example/");
        servers.rename(DEFAULT, &"x".repeat(500));
        let read = Servers::read(&servers.write());
        assert_eq!(read, servers);
        assert_eq!(addresses(&read), [DEFAULT]);
    }

    #[test]
    fn reads_a_file_with_only_addresses() {
        let servers = Servers::read("*https://a.example/\r\n");
        assert_eq!(servers.current.as_deref(), Some("https://a.example/"));
        assert_eq!(servers.all[0].name, None);
    }
}
