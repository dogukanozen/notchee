//! reads compositor expressions so a platform can check them before handing them over.

/// names an expression reads from the parameter `param`, e.g. `Width` and `Bars` in `p.Width * p.Bars.X`.
pub fn references<'a>(expression: &'a str, param: &str) -> Vec<&'a str> {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut names = Vec::new();
    for (i, _) in expression.match_indices(param) {
        let before = expression[..i].chars().next_back();
        if before.is_some_and(|c| ident(c) || c == '.') {
            continue;
        }
        let Some(rest) = expression[i + param.len()..].strip_prefix('.') else { continue };
        let name = &rest[..rest.find(|c: char| !ident(c)).unwrap_or(rest.len())];
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_each_property_once() {
        let e = "Vector3(p.Shake, 8 - p.Lift * (p.Height + 8 + 2), p.Bars.X + p.Shake)";
        assert_eq!(references(e, "p"), ["Shake", "Lift", "Height", "Bars"]);
    }

    #[test]
    fn ignores_other_identifiers_ending_in_the_parameter() {
        assert_eq!(references("Clamp(top.Width, 0, 1) + ap.X + p.Open", "p"), ["Open"]);
        assert!(references("Vector2(1, 2)", "p").is_empty());
        assert!(references("p.", "p").is_empty());
    }
}
