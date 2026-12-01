//! Which build this is: the direct download, or the Mac App Store's.
//!
//! The store's copy is built with the `store` feature and without
//! `updater`: it has no update check, because the store updates it, and it
//! cannot start the converters a stencil import uses (LibreOffice,
//! libvisio's tools), because the sandbox does not let it start programs
//! that are not its own.

/// True in the Mac App Store's build.
pub const STORE: bool = cfg!(feature = "store");

/// The edition's name, as `app_info` reports it to the page.
pub fn name() -> &'static str {
    if STORE {
        "store"
    } else {
        "direct"
    }
}

/// What to do about a converter that is not there, after a dash in the
/// message that skips the files: install it, or, in the store's copy,
/// where installing it would not help, the other ways in.
pub fn converter_advice(install: &str) -> String {
    advice_for(STORE, install)
}

fn advice_for(store: bool, install: &str) -> String {
    if store {
        "the App Store edition cannot start it. Bring the shapes in as SVG or PNG".into()
    } else {
        format!("{install} and reload")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_edition_is_the_one_this_was_built_as() {
        assert_eq!(name() == "store", cfg!(feature = "store"));
        assert_eq!(STORE, cfg!(feature = "store"));
    }

    #[test]
    fn a_missing_converter_is_installed_or_explained() {
        assert_eq!(advice_for(false, "install libreoffice-draw"), "install libreoffice-draw and reload");
        let store = advice_for(true, "install libreoffice-draw");
        assert!(store.contains("App Store edition cannot start it"), "{store}");
        assert!(!store.contains("install"), "installing would not help in the sandbox: {store}");
        // A buyer cannot get the other copy, so is not sent to it.
        assert!(!store.contains("direct download"), "{store}");
        assert!(store.contains("SVG or PNG"), "{store}");
    }
}
