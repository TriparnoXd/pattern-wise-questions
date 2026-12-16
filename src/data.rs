//! The question catalog, generated from the Google Sheet into data/questions.json
//! and compiled into the binary.

use serde::Deserialize;
use std::collections::HashMap;

#[derive(Debug, Deserialize)]
pub struct Catalog {
    pub source: String,
    pub patterns: Vec<Pattern>,
}

#[derive(Debug, Deserialize)]
pub struct Pattern {
    pub id: String,
    pub name: String,
    pub questions: Vec<Question>,
}

#[derive(Debug, Deserialize)]
pub struct Question {
    pub id: String,
    pub title: String,
    pub difficulty: Option<String>,
    pub subgroup: Option<String>,
    pub links: Vec<Link>,
    pub note: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Link {
    pub label: String,
    pub url: String,
}

/// Where a question sits in the catalog: (pattern index, question index).
pub type Position = (usize, usize);

pub struct Questions {
    pub catalog: Catalog,
    pub index: HashMap<String, Position>,
}

impl Questions {
    pub fn load() -> anyhow::Result<Self> {
        Self::from_json(include_str!("../data/questions.json"))
    }

    pub fn from_json(json: &str) -> anyhow::Result<Self> {
        let catalog: Catalog = serde_json::from_str(json)?;
        let mut index = HashMap::new();
        for (pi, p) in catalog.patterns.iter().enumerate() {
            for (qi, q) in p.questions.iter().enumerate() {
                if index.insert(q.id.clone(), (pi, qi)).is_some() {
                    anyhow::bail!("duplicate question id {}", q.id);
                }
            }
        }
        Ok(Self { catalog, index })
    }

    pub fn total(&self) -> usize {
        self.index.len()
    }

    pub fn get(&self, id: &str) -> Option<(&Pattern, &Question)> {
        let &(pi, qi) = self.index.get(id)?;
        let p = &self.catalog.patterns[pi];
        Some((p, &p.questions[qi]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_matches_sheet() {
        let q = Questions::load().unwrap();
        assert_eq!(q.catalog.patterns.len(), 16);
        assert_eq!(q.total(), 190);
        assert_eq!(q.catalog.patterns[0].name, "Two Pointers");
        assert!(q.catalog.patterns.iter().all(|p| !p.questions.is_empty()));
    }
}
