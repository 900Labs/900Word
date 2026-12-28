// Copyright 2026 900 Labs
// SPDX-License-Identifier: Apache-2.0

use std::{ffi::c_void, ptr::NonNull};

pub(crate) fn require_x11_display(display: *mut c_void) -> Result<NonNull<c_void>, rwh_06::HandleError> {
  NonNull::new(display).ok_or(rwh_06::HandleError::Unavailable)
}
