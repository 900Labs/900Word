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
    use glib::subclass::{prelude::BoxedType, register_boxed_type};
    use glib::translate::{FromGlibPtrBorrow, FromGlibPtrFull, IntoGlibPtr};
    use glib::{Error, FileError, StaticType, ToValue, Type};
    use std::sync::OnceLock;

    #[derive(Clone)]
    struct RegisteredBox;

    impl BoxedType for RegisteredBox {
        const NAME: &'static str = "Word900TestRegisteredBox";
    }

    impl StaticType for RegisteredBox {
        fn static_type() -> Type {
            static TYPE: OnceLock<Type> = OnceLock::new();
            *TYPE.get_or_init(register_boxed_type::<Self>)
        }
    }

    #[test]
    fn registers_a_unique_boxed_type_once() {
        let registered = RegisteredBox::static_type();
        assert!(registered.is_a(Type::BOXED));
        assert_eq!(Type::from_name(RegisteredBox::NAME), Some(registered));
        assert_eq!(registered, RegisteredBox::static_type());
    }

    #[test]
    fn boxed_error_value_retains_domain_code_and_message() {
        let error = Error::new(FileError::Noent, "Missing sample");
        let value = error.to_value();
        drop(error);
        let recovered = value.get::<&Error>().unwrap();
        assert!(recovered.matches(FileError::Noent));
        assert_eq!(recovered.message(), "Missing sample");
    }

    #[test]
    fn borrowing_a_boxed_error_leaves_ownership_available_for_transfer() {
        let error = Error::new(FileError::Failed, "Sample failure");
        // SAFETY: Transfer the live allocation to its exact GLib pointer type.
        let ptr: *mut glib::ffi::GError = unsafe { error.into_glib_ptr() };
        assert!(!ptr.is_null());
        {
            // SAFETY: The pointer remains live until ownership is reclaimed below.
            let borrowed = unsafe { Error::from_glib_borrow(ptr) };
            assert_eq!(borrowed.message(), "Sample failure");
        }
        // SAFETY: The borrow ended, and this is the only owning conversion.
        let owned = unsafe { Error::from_glib_full(ptr) };
        assert!(owned.matches(FileError::Failed));
        assert_eq!(owned.message(), "Sample failure");
    }
}
