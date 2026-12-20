//! Heap buffer for key material and plaintext.
//!
//! Wiped on drop. On Windows it lives on its own page-locked allocation, so it
//! is not written to the page file and locking it cannot affect neighbouring
//! heap data. Locking is best effort: if the working-set quota is exhausted the
//! buffer still works and is still wiped.

use std::fmt;
use std::ptr::NonNull;
use zeroize::Zeroize;

pub struct SecretBuf {
    ptr: NonNull<u8>,
    len: usize,
    cap: usize,
}

// SAFETY: SecretBuf uniquely owns its allocation, like a Box<[u8]>.
unsafe impl Send for SecretBuf {}
unsafe impl Sync for SecretBuf {}

impl SecretBuf {
    pub fn zeroed(len: usize) -> Self {
        let cap = len.max(1).next_multiple_of(4096);
        Self {
            ptr: sys::alloc(cap),
            len,
            cap,
        }
    }

    pub fn from_slice(bytes: &[u8]) -> Self {
        let mut buf = Self::zeroed(bytes.len());
        buf.as_mut_slice().copy_from_slice(bytes);
        buf
    }

    pub fn as_slice(&self) -> &[u8] {
        // SAFETY: ptr is valid for cap >= len initialised (zeroed) bytes.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }

    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        // SAFETY: as above, and &mut self gives exclusive access.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl Drop for SecretBuf {
    fn drop(&mut self) {
        self.as_mut_slice().zeroize();
        sys::free(self.ptr, self.cap);
    }
}

/// Never prints contents, so a stray `{:?}` cannot leak a secret.
impl fmt::Debug for SecretBuf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretBuf(<redacted>)")
    }
}

#[cfg(windows)]
mod sys {
    use std::ptr::{NonNull, null};
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
        VirtualLock, VirtualUnlock,
    };

    pub fn alloc(cap: usize) -> NonNull<u8> {
        // SAFETY: plain allocation call; the result is checked below.
        let p = unsafe { VirtualAlloc(null(), cap, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
        let Some(ptr) = NonNull::new(p.cast::<u8>()) else {
            panic!("out of memory allocating a secret buffer");
        };
        // SAFETY: the region was just committed. Failure only loses the
        // no-paging guarantee, so the result is deliberately ignored.
        unsafe { VirtualLock(ptr.as_ptr().cast(), cap) };
        ptr
    }

    pub fn free(ptr: NonNull<u8>, cap: usize) {
        // SAFETY: ptr came from alloc() and is not used after this.
        unsafe {
            VirtualUnlock(ptr.as_ptr().cast(), cap);
            VirtualFree(ptr.as_ptr().cast(), 0, MEM_RELEASE);
        }
    }
}

#[cfg(not(windows))]
mod sys {
    use std::alloc::{Layout, alloc_zeroed, dealloc, handle_alloc_error};
    use std::ptr::NonNull;

    fn layout(cap: usize) -> Layout {
        Layout::from_size_align(cap, 4096).expect("page-sized layout")
    }

    pub fn alloc(cap: usize) -> NonNull<u8> {
        // SAFETY: the layout has a non-zero size.
        let p = unsafe { alloc_zeroed(layout(cap)) };
        NonNull::new(p).unwrap_or_else(|| handle_alloc_error(layout(cap)))
    }

    pub fn free(ptr: NonNull<u8>, cap: usize) {
        // SAFETY: ptr came from alloc() with the same layout.
        unsafe { dealloc(ptr.as_ptr(), layout(cap)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_and_handles_empty_and_multi_page() {
        assert!(SecretBuf::from_slice(b"").is_empty());
        assert_eq!(SecretBuf::from_slice(b"abc").as_slice(), b"abc");
        let big = vec![7u8; 10_000];
        assert_eq!(SecretBuf::from_slice(&big).as_slice(), &big[..]);
    }

    #[test]
    fn debug_output_is_redacted() {
        let s = format!("{:?}", SecretBuf::from_slice(b"hunter2"));
        assert!(!s.contains("hunter2"));
    }
}
