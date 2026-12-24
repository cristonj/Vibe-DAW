//! Tell tabs with the same name apart by where their files are.

use std::path::Path;

/// The shortest folder that sets each tab apart from others with its name.
/// Names that are already unique get nothing.
/// `edited` says when a file was last saved, if that is known.
pub(in crate::studio) fn places(
    tabs: &[(String, Option<&Path>)],
    edited: impl Fn(&Path) -> Option<String>,
) -> Vec<Option<String>> {
    // The folders above a file, nearest first.
    let folders = |path: &Path| -> Vec<String> {
        path.ancestors()
            .skip(1)
            .filter_map(|p| Some(p.file_name()?.to_string_lossy().into_owned()))
            .collect()
    };
    let mut out: Vec<Option<String>> = vec![];
    for (i, (name, path)) in tabs.iter().enumerate() {
        let twins: Vec<_> = tabs
            .iter()
            .enumerate()
            .filter(|(j, t)| *j != i && t.0 == *name)
            .map(|(_, t)| t.1)
            .collect();
        if twins.is_empty() {
            out.push(None);
            continue;
        }
        let place = match path {
            None => "No file".into(),
            Some(path) => {
                let mine = folders(path);
                let others: Vec<_> = twins.iter().flatten().map(|p| folders(p)).collect();
                (0..mine.len())
                    .find(|&k| others.iter().all(|o| o.get(k) != Some(&mine[k])))
                    .map(|k| mine[k].clone())
                    // In one folder the date says more than the file name.
                    .or_else(|| edited(path))
                    .or_else(|| Some(path.file_stem()?.to_string_lossy().into_owned()))
                    .unwrap_or_default()
            }
        };
        let taken = |place: &str| {
            tabs[..i]
                .iter()
                .zip(&out)
                .any(|(t, o)| t.0 == *name && o.as_deref() == Some(place))
        };
        let mut unique = place.clone();
        let mut n = 2;
        while taken(&unique) {
            unique = format!("{place} {n}");
            n += 1;
        }
        out.push(Some(unique));
    }
    out
}

#[test]
fn tabs_with_one_name_get_different_labels() {
    let tab = |name: &str, path: Option<&'static str>| (name.to_string(), path.map(Path::new));
    let at = |tabs: &[(String, Option<&Path>)]| {
        let all = places(tabs, |_| None);
        all.into_iter()
            .map(|p| p.unwrap_or_default())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        at(&[
            tab("Last Light", Some("/music/album/a.vibe")),
            tab("Other", Some("/music/album/b.vibe")),
            tab("Last Light", Some("/music/demos/a.vibe")),
        ]),
        ["album", "", "demos"]
    );
    // The nearest folders match, so the next one up tells them apart.
    assert_eq!(
        at(&[
            tab("Song", Some("/one/mixes/a.vibe")),
            tab("Song", Some("/two/mixes/a.vibe")),
        ]),
        ["one", "two"]
    );
    assert_eq!(
        at(&[
            tab("Untitled", Some("/m/Untitled - 1.vibe")),
            tab("Untitled", Some("/m/Untitled - 2.vibe")),
            tab("Untitled", None),
            tab("Untitled", None),
        ]),
        ["Untitled - 1", "Untitled - 2", "No file", "No file 2"]
    );
}
