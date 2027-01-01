//! What is true of a change, whoever asks.

use polder_core::domain::{FreeText, Invalid};

/// Often the first line of a commit, and sometimes all of it.
pub type Title = FreeText<1000>;
/// Such as a number, a commit or the name of an image.
pub type Version = FreeText<200>;
pub type Url = FreeText<2000>;

pub struct Details {
    pub title: Title,
    pub version: Option<Version>,
    pub url: Option<Url>,
}

impl Details {
    pub fn parse(
        title: String,
        version: Option<String>,
        url: Option<String>,
    ) -> Result<Self, Invalid> {
        Ok(Self {
            title: Title::parse("title", title)?,
            version: version
                .map(|version| Version::parse("version", version))
                .transpose()?,
            url: url.map(|url| Url::parse("url", url)).transpose()?,
        })
    }
}
