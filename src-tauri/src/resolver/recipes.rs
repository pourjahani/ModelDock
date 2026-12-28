use crate::types::Recipe;

const EMBEDDED_RECIPES_JSON: &str = include_str!("../../assets/recipes.json");

pub fn load_recipes(override_path: Option<&std::path::Path>) -> Vec<Recipe> {
    if let Some(p) = override_path {
        if p.exists() {
            if let Ok(raw) = std::fs::read_to_string(p) {
                if let Ok(parsed) = serde_json::from_str::<Vec<Recipe>>(&raw) {
                    return parsed;
                }
            }
        }
    }
    serde_json::from_str::<Vec<Recipe>>(EMBEDDED_RECIPES_JSON).unwrap_or_default()
}

pub fn match_recipes(recipes: &[Recipe], key: &str) -> Vec<Recipe> {
    let lower = key.to_ascii_lowercase();
    recipes
        .iter()
        .filter(|r| {
            r.source_org
                .as_ref()
                .map(|o| lower.contains(&o.to_ascii_lowercase()))
                .unwrap_or(false)
                || lower.contains(&r.source_repo.to_ascii_lowercase())
                || (lower.contains("ideogram") && r.id.contains("ideogram"))
        })
        .cloned()
        .collect()
}
