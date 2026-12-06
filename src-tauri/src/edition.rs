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

/// What to do about a converter that is not there: what this system's
/// copy is told (to install it, or to reinstall Corelens where it ships
/// with it), or, in the store's copy, where installing it would not help,
/// that the store's copy cannot start one.
pub fn converter_advice(direct: crate::shapeconv::Advice) -> crate::shapeconv::Advice {
    advice_for(STORE, direct)
}

fn advice_for(store: bool, direct: crate::shapeconv::Advice) -> crate::shapeconv::Advice {
    if store {
        crate::shapeconv::Advice::StoreEdition
    } else {
        direct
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
        use crate::shapeconv::Advice;
        assert_eq!(
            advice_for(false, Advice::InstallLibreofficeDraw),
            Advice::InstallLibreofficeDraw
        );
        assert_eq!(
            advice_for(false, Advice::ReinstallCorelens),
            Advice::ReinstallCorelens
        );
        // In the sandbox installing would not help, whatever the system
        // would have said; the page words this one (iconLibrary.advice.storeEdition).
        for direct in [
            Advice::InstallLibreofficeDraw,
            Advice::InstallLibreoffice,
            Advice::InstallLibvisioTools,
            Advice::BrewLibvisio,
            Advice::ReinstallCorelens,
        ] {
            assert_eq!(advice_for(true, direct), Advice::StoreEdition);
        }
    }
}
