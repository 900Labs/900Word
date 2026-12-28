#![cfg(target_os = "linux")]

use glib::variant::ToVariant;

mod checked_display {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../vendor/tao/src/platform_impl/linux/checked_display.rs"
    ));
}

#[test]
fn unavailable_x11_display_is_a_handle_error() {
    assert!(matches!(
        checked_display::require_x11_display(std::ptr::null_mut()),
        Err(rwh_06::HandleError::Unavailable)
    ));
}

#[test]
fn glib_string_arrays_preserve_unicode_in_both_directions() {
    let variant = vec!["alpha", "βeta", "👩🏽‍💻", ""].to_variant();
    let mut iter = variant.array_iter_str().unwrap();
    assert_eq!(iter.next(), Some("alpha"));
    assert_eq!(iter.next_back(), Some(""));
    assert_eq!(iter.len(), 2);
    assert_eq!(iter.next(), Some("βeta"));
    assert_eq!(iter.next_back(), Some("👩🏽‍💻"));
    assert_eq!(iter.next(), None);
    assert_eq!(iter.next_back(), None);
}
