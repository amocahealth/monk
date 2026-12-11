//! Typed frontmatter properties (docs/adr/0006). Obsidian gives each
//! property name one value type for the whole vault, kept in
//! `.obsidian/types.json`; Monk reads the same names and adds `link`.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A property's value type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PropType {
    /// A string.
    Text,
    /// A number.
    Number,
    /// `true` or `false`.
    Checkbox,
    /// `YYYY-MM-DD`.
    Date,
    /// `YYYY-MM-DDTHH:MM:SS`.
    Datetime,
    /// A list of text values (Obsidian's "List").
    Multitext,
    /// The `tags` list.
    Tags,
    /// The `aliases` list.
    Aliases,
    /// Monk's: a `[[wikilink]]`, or a list of them. Obsidian stores these
    /// as `text` or `multitext`.
    Link,
}

impl PropType {
    /// Every type.
    pub const ALL: [PropType; 9] = [
        PropType::Text,
        PropType::Number,
        PropType::Checkbox,
        PropType::Date,
        PropType::Datetime,
        PropType::Multitext,
        PropType::Tags,
        PropType::Aliases,
        PropType::Link,
    ];

    /// The type's name, as `types.json` writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            PropType::Text => "text",
            PropType::Number => "number",
            PropType::Checkbox => "checkbox",
            PropType::Date => "date",
            PropType::Datetime => "datetime",
            PropType::Multitext => "multitext",
            PropType::Tags => "tags",
            PropType::Aliases => "aliases",
            PropType::Link => "link",
        }
    }

    /// A type name as Obsidian or a `.monk/types` file writes it; `list`
    /// is accepted for `multitext`. Case is ignored.
    pub fn parse(name: &str) -> Option<PropType> {
        let name = name.trim().to_ascii_lowercase();
        if name == "list" {
            return Some(PropType::Multitext);
        }
        PropType::ALL.into_iter().find(|t| t.as_str() == name)
    }

    /// Whether values of this type are lists.
    pub fn is_list(self) -> bool {
        matches!(
            self,
            PropType::Multitext | PropType::Tags | PropType::Aliases
        )
    }
}

impl fmt::Display for PropType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Where a property's type came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TypeSource {
    /// `.obsidian/types.json`, vault-wide.
    Vault,
    /// The note's type definition (`.monk/types/<Type>.toml`).
    Type,
    /// Read from the value, as Obsidian does for a property it has not
    /// seen.
    Inferred,
}

/// One frontmatter property, read as its type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Property {
    /// The frontmatter key.
    pub key: String,
    /// The value type.
    #[serde(rename = "type")]
    pub ty: PropType,
    /// Where `ty` came from.
    pub source: TypeSource,
    /// The value as `ty`: a string (text, link target as written, ISO
    /// `YYYY-MM-DD` date or `YYYY-MM-DDTHH:MM:SS` datetime), a number, a
    /// boolean, a list of strings, or `null` when empty. When the raw value
    /// does not fit `ty`, the raw value as it was.
    pub value: Value,
    /// Whether the raw value fits `ty`. An empty value always fits.
    pub valid: bool,
    /// For a link property, the typed relationship its type definition
    /// declares (`SUPPORTS`, `CITES`, ...; ADR 0030): the graph gets that
    /// edge beside `LINKS_TO`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relation: Option<String>,
}
