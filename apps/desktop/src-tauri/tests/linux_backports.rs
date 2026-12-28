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

#[test]
fn glib_truncation_preserves_prefix_and_releases_only_removed_objects() {
    use glib::{Object, ObjectExt, PtrSlice};

    let first = Object::new::<Object>();
    let second = Object::new::<Object>();
    let retained = first.downgrade();
    let removed = second.downgrade();
    let mut objects = PtrSlice::from(vec![first, second]);
    objects.truncate(3);
    assert_eq!(objects.len(), 2);
    objects.truncate(1);
    assert_eq!(objects.len(), 1);
    assert_eq!(retained.upgrade().as_ref(), objects.first());
    assert!(removed.upgrade().is_none());
    objects.truncate(0);
    assert!(objects.is_empty() && retained.upgrade().is_none());
}

#[test]
fn glib_boxed_value_copy_outlives_the_original() {
    use glib::{BoxedValue, ToValue};

    let value = BoxedValue("βeta".to_value()).to_value();
    let copied = value.clone();
    drop(value);
    let unboxed = copied.get::<BoxedValue>().unwrap();
    drop(copied);
    assert_eq!(unboxed.get::<String>().unwrap(), "βeta");
}

// Adapted from glib 0.18.5 src/subclass/boxed.rs (MIT, vendor/glib/COPYRIGHT).
// Run the registration, conversion and borrow checks as a consumer. Cargo
// does not run the dependency's own unit tests in this workspace.
mod boxed_registration {
    use glib::prelude::*;
    use glib::translate::{FromGlibPtrBorrow, FromGlibPtrFull, IntoGlibPtr};

    #[derive(Clone, Debug, PartialEq, Eq, glib::Boxed)]
    #[boxed_type(name = "MyBoxed")]
    struct MyBoxed(String);

    #[test]
    fn test_register() {
        assert!(MyBoxed::static_type().is_valid());
    }

    #[test]
    fn test_value() {
        assert!(MyBoxed::static_type().is_valid());

        let b = MyBoxed(String::from("abc"));
        let v = b.to_value();
        let b2 = v.get::<&MyBoxed>().unwrap();
        assert_eq!(&b, b2);
    }

    #[test]
    fn test_from_glib_borrow() {
        assert!(MyBoxed::static_type().is_valid());

        let b = MyBoxed(String::from("abc"));
        // SAFETY: Each pointer originates from this owned MyBoxed. The borrow
        // ends before we transfer ownership back exactly once.
        let raw_ptr = unsafe { MyBoxed::into_glib_ptr(b) };

        // test that the from_glib_borrow does not take ownership of the raw_ptr
        let _ = unsafe { MyBoxed::from_glib_borrow(raw_ptr) };

        let new_b = unsafe { MyBoxed::from_glib_full(raw_ptr) };

        assert_eq!(new_b.0, "abc".to_string());
    }
}
