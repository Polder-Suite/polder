//! The products of this installation, for links in the screens, and Polder Hub, where
//! people sign in. A product works the same without the other products and does not call
//! them.
//!
//! Each is a program with its own address, or all run in one program under one address,
//! see [`all`].

use serde::Serialize;

use crate::config::{ConfigError, origin};

const HUB: &str = "hub";

/// What can be given in each product. Hub needs all of them, to make tokens.
pub mod permissions {
    pub const HUB: &[&str] = &[
        "products:use",
        "people:read",
        "people:write",
        "accounts:write",
    ];
    pub const ON_CALL: &[&str] = &[
        "events:write",
        "alerts:read",
        "alerts:write",
        "people:read",
        "people:write",
        "accounts:write",
        "schedules:read",
        "schedules:write",
        "policies:read",
        "policies:write",
        "incidents:read",
        "incidents:write",
    ];
    pub const CATALOG: &[&str] = &[
        "services:read",
        "services:write",
        "sources:write",
        "changes:write",
        "teams:read",
        "teams:write",
        "people:read",
        "people:write",
        "accounts:write",
    ];
    pub const WORK: &[&str] = &[
        "items:read",
        "items:write",
        "projects:read",
        "projects:write",
        "people:read",
        "people:write",
        "accounts:write",
    ];
    pub const DOCS: &[&str] = &[
        "pages:read",
        "pages:write",
        "spaces:read",
        "spaces:write",
        "people:read",
        "people:write",
        "accounts:write",
    ];

    /// Empty for a product that there is not.
    pub fn of(product: &str) -> &'static [&'static str] {
        match product {
            "hub" => HUB,
            "on-call" => ON_CALL,
            "catalog" => CATALOG,
            "work" => WORK,
            "docs" => DOCS,
            _ => &[],
        }
    }
}

struct Known {
    key: &'static str,
    name: &'static str,
    description: &'static str,
    /// The environment variable that holds its address in the browser.
    variable: &'static str,
}

/// In the order of the menu.
const KNOWN: [Known; 5] = [
    Known {
        key: "on-call",
        name: "On-call",
        description: "Alerts, incidents and who is on call",
        variable: "ON_CALL_URL",
    },
    Known {
        key: "catalog",
        name: "Catalog",
        description: "What you run and who owns it",
        variable: "CATALOG_URL",
    },
    Known {
        key: "work",
        name: "Work",
        description: "Tasks, bugs and stories",
        variable: "WORK_URL",
    },
    Known {
        key: "docs",
        name: "Docs",
        description: "Pages and runbooks",
        variable: "DOCS_URL",
    },
    Known {
        key: HUB,
        name: "Polder Hub",
        description: "Your account and the people",
        variable: "HUB_URL",
    },
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstalledProduct {
    key: &'static str,
    name: &'static str,
    description: &'static str,
    /// `None` for the product that answers.
    url: Option<String>,
}

impl InstalledProduct {
    pub fn key(&self) -> &'static str {
        self.key
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    /// `None` for the product that answers.
    pub fn url(&self) -> Option<&str> {
        self.url.as_deref()
    }
}

/// The product with this command, and the others that have an address. Only Hub works
/// without Hub.
pub fn from_env(command: &str) -> Result<Vec<InstalledProduct>, ConfigError> {
    from_lookup(command, |name| std::env::var(name).ok())
}

/// `lookup` finds the value of an environment variable.
pub fn from_lookup(
    command: &str,
    lookup: impl Fn(&str) -> Option<String>,
) -> Result<Vec<InstalledProduct>, ConfigError> {
    let mut products = Vec::new();
    for known in &KNOWN {
        // One set of variables can be shared by all products, so a product
        // skips its own.
        let url = if command.strip_prefix("polder-") == Some(known.key) {
            None
        } else {
            match lookup(known.variable).filter(|url| !url.is_empty()) {
                Some(url) => Some(origin(&url).ok_or(ConfigError::InvalidAddress(known.variable))?),
                None if known.key == HUB => return Err(ConfigError::MissingHub),
                None => continue,
            }
        };
        products.push(InstalledProduct {
            key: known.key,
            name: known.name,
            description: known.description,
            url,
        });
    }
    Ok(products)
}

/// Every product, when one program serves them all at `public_url`, which has no slash at
/// the end: Hub at that address and the others below it, such as `{public_url}/on-call`.
/// `own_id` is the product that asks, which gets no address.
pub fn all(own_id: &str, public_url: &str) -> Vec<InstalledProduct> {
    KNOWN
        .iter()
        .map(|known| InstalledProduct {
            key: known.key,
            name: known.name,
            description: known.description,
            url: (known.key != own_id).then(|| match known.key {
                HUB => public_url.to_owned(),
                key => format!("{public_url}/{key}"),
            }),
        })
        .collect()
}

/// Where people sign in. Hub itself has none.
pub(crate) fn hub_url(products: &[InstalledProduct]) -> Option<&str> {
    let hub = products.iter().find(|product| product.key == HUB)?;
    hub.url.as_deref()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(command: &str, set: &[(&str, &str)]) -> Result<Vec<(String, String)>, ConfigError> {
        let hub = ("HUB_URL", "https://hub.acme.example");
        let products = from_lookup(command, |name| {
            set.iter()
                .chain([&hub])
                .find(|(found, _)| *found == name)
                .map(|(_, value)| (*value).to_owned())
        })?;
        Ok(products
            .into_iter()
            .filter(|product| product.key != HUB)
            .map(|product| (product.key.to_owned(), product.url.unwrap_or_default()))
            .collect())
    }

    fn listed(key: &str, url: &str) -> (String, String) {
        (key.to_owned(), url.to_owned())
    }

    #[test]
    fn without_addresses_a_product_knows_only_itself() {
        assert_eq!(load("polder-on-call", &[]), Ok(vec![listed("on-call", "")]));
        let empty = [("CATALOG_URL", "")];
        assert_eq!(
            load("polder-on-call", &empty),
            Ok(vec![listed("on-call", "")])
        );
    }

    #[test]
    fn a_product_needs_hub_and_hub_does_not() {
        for empty in [None, Some(String::new())] {
            let error = from_lookup("polder-work", |_| empty.clone()).unwrap_err();
            assert_eq!(error, ConfigError::MissingHub);
            assert!(error.to_string().starts_with("HUB_URL is not set. "));
        }
        let products = from_lookup("polder-work", |name| {
            (name == "HUB_URL").then(|| "http://Hub.example:80/".to_owned())
        });
        assert_eq!(hub_url(&products.unwrap()), Some("http://hub.example"));
        let products = from_lookup("polder-hub", |_| None).unwrap();
        assert_eq!(products.len(), 1);
        assert_eq!(hub_url(&products), None);
    }

    #[test]
    fn in_one_program_hub_has_the_address_and_the_others_a_path() {
        let urls = |own: &str| -> Vec<(&str, Option<String>)> {
            let products = all(own, "https://polder.acme.example");
            products.into_iter().map(|p| (p.key, p.url)).collect()
        };
        let at = |path: &str| Some(format!("https://polder.acme.example{path}"));
        assert_eq!(
            urls("on-call"),
            [
                ("on-call", None),
                ("catalog", at("/catalog")),
                ("work", at("/work")),
                ("docs", at("/docs")),
                ("hub", at("")),
            ]
        );
        assert_eq!(urls("hub")[4], ("hub", None));
        assert_eq!(hub_url(&all("hub", "https://polder.acme.example")), None);
    }

    #[test]
    fn lists_the_products_with_an_address() {
        let set = [
            ("DOCS_URL", "http://127.0.0.1:4103/"),
            ("WORK_URL", "http://127.0.0.1:4102"),
            ("CATALOG_URL", "https://Catalog.acme.example/"),
        ];
        assert_eq!(
            load("polder-on-call", &set),
            Ok(vec![
                listed("on-call", ""),
                listed("catalog", "https://catalog.acme.example"),
                listed("work", "http://127.0.0.1:4102"),
                listed("docs", "http://127.0.0.1:4103"),
            ])
        );
        assert_eq!(load("polder-docs", &set).map(|all| all.len()), Ok(3));
    }

    #[test]
    fn refuses_an_address_that_is_not_a_scheme_and_a_host() {
        for url in [
            "catalog.acme.example",
            "ftp://catalog.acme.example",
            "javascript:alert(1)",
            "https://acme.example/catalog",
            "https://acme.example?a=b",
            "https://me@acme.example",
            "https://",
            "http://:4100",
        ] {
            let error = load("polder-on-call", &[("CATALOG_URL", url)]).unwrap_err();
            assert_eq!(error, ConfigError::InvalidAddress("CATALOG_URL"), "{url}");
            assert!(error.to_string().starts_with("CATALOG_URL is not valid. "));
        }
    }

    #[test]
    fn ignores_its_own_address() {
        for url in ["https://on-call.acme.example", "nonsense"] {
            let set = [("ON_CALL_URL", url), ("WORK_URL", "https://work.example")];
            assert_eq!(
                load("polder-on-call", &set),
                Ok(vec![
                    listed("on-call", ""),
                    listed("work", "https://work.example")
                ])
            );
        }
    }
}
