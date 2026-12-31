//! The products of this installation, only for links in the screens. Servers do
//! not call each other, and a product works the same without any of these.

use serde::Serialize;

use crate::config::{ConfigError, origin};

struct Known {
    key: &'static str,
    name: &'static str,
    description: &'static str,
    /// The environment variable that holds its address in the browser.
    variable: &'static str,
}

/// In the order of the menu.
const KNOWN: [Known; 4] = [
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
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstalledProduct {
    key: &'static str,
    name: &'static str,
    description: &'static str,
    /// `None` for the product that answers.
    url: Option<String>,
}

/// The product with this command, and the others that have an address.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn load(command: &str, set: &[(&str, &str)]) -> Result<Vec<(String, String)>, ConfigError> {
        let products = from_lookup(command, |name| {
            set.iter()
                .find(|(found, _)| *found == name)
                .map(|(_, value)| (*value).to_owned())
        })?;
        Ok(products
            .into_iter()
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
