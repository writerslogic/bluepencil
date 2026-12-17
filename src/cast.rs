//! The characters an author names, for the names and dialogue BluePencil reads with Narrative Graph.
use std::collections::HashMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Cast {
    pub characters: Vec<Character>,
    /// Whether `characters` lists everyone who speaks, so that dialogue is given only to them. A
    /// partial list would leave the other speakers' lines without one.
    pub complete: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Character {
    /// The name to show, such as "Elizabeth Bennet".
    pub name: String,
    /// Other names the text uses for the character, such as "Lizzy" or "Miss Bennet".
    pub aliases: Vec<String>,
    /// The character who tells the story as "I".
    pub narrator: bool,
}

impl Character {
    /// The ID Narrative Graph reports for the character: the name in lowercase, without periods,
    /// with words joined by underscores.
    pub fn id(&self) -> String {
        id(&self.name)
    }

    fn names(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.name.as_str()).chain(self.aliases.iter().map(String::as_str))
    }
}

fn id(name: &str) -> String {
    name.split_whitespace()
        .map(|word| word.replace('.', "").to_lowercase())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("_")
}

impl Cast {
    pub fn is_empty(&self) -> bool {
        self.characters.is_empty()
    }

    /// The name to show for a speaker or mention ID, where the ID is a listed character's.
    pub fn name_of(&self, id: &str) -> Option<&str> {
        self.characters.iter().find(|character| character.id() == id).map(|character| character.name.as_str())
    }

    /// Checks that each character has a name, that no name or alias belongs to two characters, and
    /// that at most one character is the narrator.
    pub fn validate(&self) -> Result<(), String> {
        let mut owners = HashMap::new();
        let mut ids = HashMap::new();
        for character in &self.characters {
            let id = character.id();
            if id.is_empty() {
                return Err("every character needs a name".into());
            }
            if let Some(other) = ids.insert(id, &character.name) {
                return Err(format!("\"{other}\" and \"{}\" are the same name", character.name));
            }
            for name in character.names() {
                let key = name.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
                if let Some(other) = owners.insert(key, &character.name)
                    && *other != character.name
                {
                    return Err(format!("\"{name}\" names both \"{other}\" and \"{}\"", character.name));
                }
            }
        }
        if self.characters.iter().filter(|character| character.narrator).count() > 1 {
            return Err("only one character can be the narrator".into());
        }
        Ok(())
    }

    /// Narrative Graph's options for this cast: each name and alias maps to the character, and a
    /// complete cast also limits who can speak.
    #[cfg(feature = "graph")]
    pub(crate) fn options(&self) -> narrative_graph::Options {
        let mut options = narrative_graph::Options::default();
        for character in &self.characters {
            let id = character.id();
            options.aliases.extend(character.names().map(|name| (name.to_owned(), id.clone())));
            if self.complete {
                options
                    .cast
                    .push(narrative_graph::CastMember { id, aliases: character.names().map(str::to_owned).collect() });
            }
        }
        options
    }

    #[cfg(feature = "graph")]
    pub(crate) fn context(&self) -> narrative_graph::Context {
        let context = narrative_graph::Context::default();
        match self.characters.iter().find(|character| character.narrator) {
            Some(narrator) => context.with_narrator(&narrator.id()),
            None => context,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn character(name: &str, aliases: &[&str], narrator: bool) -> Character {
        Character { name: name.into(), aliases: aliases.iter().map(|&a| a.into()).collect(), narrator }
    }

    #[test]
    fn a_name_belongs_to_one_character_and_one_character_narrates() {
        let cast = |characters| Cast { characters, complete: false };
        let lizzy = character("Elizabeth Bennet", &["Lizzy", "lizzy"], true);
        let jane = character("Jane Bennet", &["Jane"], false);
        assert_eq!(cast(vec![lizzy.clone(), jane.clone()]).validate(), Ok(()));
        let narrators = cast(vec![lizzy.clone(), character("Jane Bennet", &[], true)]);
        assert!(narrators.validate().is_err());
        let shared = cast(vec![lizzy.clone(), character("Jane Bennet", &["LIZZY"], false)]);
        assert!(shared.validate().unwrap_err().contains("\"LIZZY\" names both"));
        assert!(cast(vec![lizzy, character("elizabeth  Bennet.", &[], false)]).validate().is_err());
        assert!(cast(vec![character(" . ", &[], false)]).validate().is_err());
        assert_eq!(jane.id(), "jane_bennet");
        assert_eq!(character("Mr. Darcy", &[], false).id(), "mr_darcy");
    }
}
