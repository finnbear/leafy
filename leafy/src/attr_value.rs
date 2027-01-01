use std::borrow::Cow;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::ops::Deref;
use std::ptr::NonNull;
use std::rc::Rc;

/// An immutable string that is cheap to clone: either `'static` or
/// reference counted. Equality is by contents.
///
/// (Two registers, with which kind it is in the length's top bit, which no
/// length has, so that code building and passing it is small.)
pub struct AttrValue {
    ptr: NonNull<u8>,
    /// The length, and `OWNED` if `ptr` is from `Rc::<str>::into_raw`.
    len: usize,
    _marker: PhantomData<Rc<str>>,
}

const OWNED: usize = 1 << (usize::BITS - 1);

/// Counts a clone of the string `ptr` and `len` describe.
///
/// (Here and elsewhere, out of line only on wasm, where size matters most.)
#[cfg_attr(target_arch = "wasm32", inline(never))]
fn inc(ptr: NonNull<u8>, len: usize) {
    if len & OWNED != 0 {
        // SAFETY: from `Rc::into_raw`, and live (it's being cloned).
        unsafe { Rc::increment_strong_count(str_of(ptr, len)) }
    }
}

/// Drops a clone of the string `ptr` and `len` describe.
#[cfg_attr(target_arch = "wasm32", inline(never))]
fn dec(ptr: NonNull<u8>, len: usize) {
    if len & OWNED != 0 {
        // SAFETY: from `Rc::into_raw`, and dropped once per clone.
        unsafe { Rc::decrement_strong_count(str_of(ptr, len)) }
    }
}

#[inline(always)]
fn str_of(ptr: NonNull<u8>, len: usize) -> *const str {
    std::ptr::slice_from_raw_parts(ptr.as_ptr(), len & !OWNED) as *const str
}

impl Clone for AttrValue {
    #[inline]
    fn clone(&self) -> Self {
        inc(self.ptr, self.len);
        Self {
            ptr: self.ptr,
            len: self.len,
            _marker: PhantomData,
        }
    }
}

impl Drop for AttrValue {
    #[inline]
    fn drop(&mut self) {
        dec(self.ptr, self.len);
    }
}

impl AttrValue {
    /// A `'static` string.
    #[allow(non_snake_case)]
    #[inline]
    pub const fn Static(s: &'static str) -> Self {
        Self {
            // SAFETY: a reference's pointer isn't null.
            ptr: unsafe { NonNull::new_unchecked(s.as_ptr() as *mut u8) },
            len: s.len(),
            _marker: PhantomData,
        }
    }

    /// A reference-counted string.
    #[allow(non_snake_case)]
    #[inline]
    pub fn Rc(s: Rc<str>) -> Self {
        let len = s.len() | OWNED;
        Self {
            // SAFETY: an `Rc`'s pointer isn't null.
            ptr: unsafe { NonNull::new_unchecked(Rc::into_raw(s) as *mut u8) },
            len,
            _marker: PhantomData,
        }
    }

    /// The string.
    #[inline]
    pub fn as_str(&self) -> &str {
        self
    }
}

impl Default for AttrValue {
    #[inline]
    fn default() -> Self {
        Self::Static("")
    }
}

impl Deref for AttrValue {
    type Target = str;
    #[inline]
    fn deref(&self) -> &str {
        // SAFETY: a `'static` string, or one `self` keeps alive.
        unsafe { &*str_of(self.ptr, self.len) }
    }
}

impl AsRef<str> for AttrValue {
    #[inline]
    fn as_ref(&self) -> &str {
        self
    }
}

impl std::borrow::Borrow<str> for AttrValue {
    #[inline]
    fn borrow(&self) -> &str {
        self
    }
}

impl PartialEq for AttrValue {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}
impl Eq for AttrValue {}

impl PartialEq<str> for AttrValue {
    fn eq(&self, other: &str) -> bool {
        &**self == other
    }
}
impl PartialEq<&str> for AttrValue {
    fn eq(&self, other: &&str) -> bool {
        &**self == *other
    }
}
impl PartialEq<String> for AttrValue {
    fn eq(&self, other: &String) -> bool {
        **self == **other
    }
}

impl PartialOrd for AttrValue {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for AttrValue {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (**self).cmp(&**other)
    }
}

impl Hash for AttrValue {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (**self).hash(state)
    }
}

impl fmt::Display for AttrValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self)
    }
}

impl fmt::Debug for AttrValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

impl From<&'static str> for AttrValue {
    #[inline]
    fn from(s: &'static str) -> Self {
        Self::Static(s)
    }
}

impl From<String> for AttrValue {
    #[inline(never)]
    fn from(s: String) -> Self {
        Self::Rc(Rc::from(s))
    }
}

impl From<&String> for AttrValue {
    #[inline(never)]
    fn from(s: &String) -> Self {
        Self::Rc(Rc::from(s.as_str()))
    }
}

impl From<Rc<str>> for AttrValue {
    #[inline]
    fn from(s: Rc<str>) -> Self {
        Self::Rc(s)
    }
}

impl From<Cow<'static, str>> for AttrValue {
    #[inline(never)]
    fn from(s: Cow<'static, str>) -> Self {
        match s {
            Cow::Borrowed(s) => Self::Static(s),
            Cow::Owned(s) => s.into(),
        }
    }
}

impl From<&AttrValue> for AttrValue {
    #[inline]
    fn from(s: &AttrValue) -> Self {
        s.clone()
    }
}

impl From<AttrValue> for String {
    fn from(s: AttrValue) -> Self {
        s.to_string()
    }
}
