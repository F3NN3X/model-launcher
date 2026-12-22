//! The icons that the window draws: the kit's usual set, and those from its
//! catalog that are not in it. All of them would make the program much larger.

use std::borrow::Cow;

use gpui_kit::{
    AssetSource, Result, SharedString,
    assets::{Assets, icon_assets},
};

// One that is missing here and in the usual set stays blank; see the test.
icon_assets!(Extra, [CircleQuestionMark]);

pub struct Glyphs;

impl AssetSource for Glyphs {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        // First, as the usual set has an error for what it does not hold.
        match Extra.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = Assets.list(path)?;
        paths.extend(Extra.list(path)?);
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::assets::IconName;
    use std::{collections::BTreeSet, fs, path::Path};

    /// The name of every icon in the source in `dir`.
    fn icons_used(dir: &Path, found: &mut BTreeSet<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                icons_used(&path, found);
            } else if !path.ends_with("glyphs.rs") {
                let source = fs::read_to_string(&path).unwrap();
                let names = source.split("IconName::").skip(1).map(|rest| {
                    let name = rest.chars().take_while(char::is_ascii_alphanumeric);
                    name.collect::<String>()
                });
                found.extend(names);
            }
        }
    }

    #[test]
    fn no_icon_stays_blank() {
        let mut used = BTreeSet::new();
        icons_used(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut used,
        );
        assert!(used.contains("CircleQuestionMark"), "{used:?}");
        for name in used {
            let icon = IconName::ALL
                .iter()
                .find(|icon| format!("{icon:?}") == name);
            let icon = icon.unwrap_or_else(|| panic!("there is no icon {name}"));
            let loaded = Glyphs.load(&icon.path());
            assert!(matches!(loaded, Ok(Some(_))), "{name} would stay blank");
        }
    }
}
