use std::sync::{Arc, OnceLock};

use resvg::usvg::fontdb;

pub const DEFAULT_FONT_FAMILY: &str = "sans-serif";

pub const GENERIC_FAMILIES: [&str; 3] = ["sans-serif", "serif", "monospace"];

pub fn database() -> &'static Arc<fontdb::Database> {
    static DATABASE: OnceLock<Arc<fontdb::Database>> = OnceLock::new();

    DATABASE.get_or_init(|| {
        let mut database = fontdb::Database::new();
        database.load_system_fonts();
        Arc::new(database)
    })
}

pub fn system_families() -> &'static [String] {
    static FAMILIES: OnceLock<Vec<String>> = OnceLock::new();

    FAMILIES.get_or_init(|| {
        let mut families: Vec<String> = Vec::new();

        for face in database().faces() {
            for (name, _) in &face.families {
                let name = name.trim();
                let known = families
                    .iter()
                    .any(|family| family.eq_ignore_ascii_case(name));

                if name.is_empty() || known {
                    continue;
                }

                families.push(name.to_string());
            }
        }

        families.sort_by_key(|name| name.to_lowercase());
        families
    })
}

pub fn resolve(family: &str) -> &str {
    match family.trim() {
        "" => DEFAULT_FONT_FAMILY,
        family => family,
    }
}

pub fn default_family() -> String {
    DEFAULT_FONT_FAMILY.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_choice_falls_back_to_the_default_family() {
        assert_eq!(resolve(""), DEFAULT_FONT_FAMILY);
        assert_eq!(resolve("   "), DEFAULT_FONT_FAMILY);
    }

    #[test]
    fn a_chosen_family_is_trimmed_and_kept() {
        assert_eq!(resolve("  DejaVu Sans  "), "DejaVu Sans");
        assert_eq!(resolve("monospace"), "monospace");
    }

    #[test]
    fn the_system_families_are_sorted_unique_and_cached() {
        let families = system_families();

        assert_eq!(families, system_families());
        assert!(!families.is_empty(), "no system font was found");
        assert!(
            families
                .windows(2)
                .all(|pair| pair[0].to_lowercase() < pair[1].to_lowercase()),
            "{:?}",
            &families[..families.len().min(5)]
        );
    }

    #[test]
    fn the_database_keeps_every_system_face() {
        assert!(!database().is_empty());
    }
}
