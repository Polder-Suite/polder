//! The servers someone added, and which one is open.

/// The installation that is there before someone adds their own.
pub const DEFAULT: &str = "https://app.poldersuite.com/";

/// Kept as a text file: one address per line, the open one marked with `*`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Servers {
    pub all: Vec<String>,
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
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
            match line.strip_prefix('*') {
                Some(address) => {
                    servers.open(address);
                }
                None => servers.add(line),
            }
        }
        servers
    }

    pub fn write(&self) -> String {
        self.all
            .iter()
            .map(|address| {
                let mark = if self.current.as_ref() == Some(address) {
                    "*"
                } else {
                    ""
                };
                format!("{mark}{address}\n")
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
        self.all.retain(|known| known != address);
        if self.current.as_deref() == Some(address) {
            self.current = None;
        }
    }

    fn add(&mut self, address: &str) {
        if !self.all.iter().any(|known| known == address) {
            self.all.push(address.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT, Servers};

    #[test]
    fn starts_with_the_hosted_installation_open() {
        let servers = Servers::first_run();
        assert_eq!(servers.all, [DEFAULT]);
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
        assert_eq!(servers.all, ["https://a.example/", "https://b.example/"]);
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
        assert_eq!(servers.all, ["https://a.example/"]);
        assert_eq!(servers.current, None);
    }

    #[test]
    fn removing_another_server_keeps_the_open_one() {
        let mut servers = Servers::read("https://a.example/\n*https://b.example/\n");
        servers.remove("https://a.example/");
        assert_eq!(servers.current.as_deref(), Some("https://b.example/"));
    }
}
