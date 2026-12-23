//! File names every desktop accepts, from names people typed.

/// Make `name` safe as a file name on Windows, macOS and Linux, without its extension.
pub(crate) fn file_name(name: &str) -> String {
    fn trim(s: &str) -> &str {
        s.trim().trim_end_matches(['.', ' '])
    }
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let short: String = trim(&clean).chars().take(64).collect();
    let short = trim(&short);
    if short.is_empty() {
        return "Untitled".into();
    }
    // Windows keeps these for devices, whatever follows the first dot.
    let stem = short.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_ascii_uppercase();
    let port = ["COM", "LPT"]
        .iter()
        .find_map(|p| stem.strip_prefix(p))
        .is_some_and(|n| n.len() == 1 && ("1"..="9").contains(&n));
    if port || ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) {
        return format!("_{short}");
    }
    short.into()
}

#[test]
fn names_keep_their_punctuation_and_stay_safe() {
    for (name, safe) in [
        ("Don't Stop (v1.2) - Radio", "Don't Stop (v1.2) - Radio"),
        ("a/b\\c:d*e?\"<>|\n", "a_b_c_d_e______"),
        ("CON", "_CON"),
        ("con.mix", "_con.mix"),
        ("Lpt9", "_Lpt9"),
        ("COM10", "COM10"),
        ("Console", "Console"),
        ("...", "Untitled"),
        ("  ", "Untitled"),
        ("Fade out... ", "Fade out"),
        ("Café 🎸", "Café 🎸"),
    ] {
        assert_eq!(file_name(name), safe);
    }
    assert_eq!(file_name(&"é".repeat(300)).chars().count(), 64);
}
