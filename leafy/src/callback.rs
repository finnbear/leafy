//! [`Callback`]: a reference-counted function, compared by identity.
//!
//! Not `Rc<dyn Fn>`: a `dyn Fn` vtable has six entries, including a
//! `call_once` shim the compiler generates for every closure type. Here each
//! closure type costs one `call` function (its body) and, only if it owns
//! something to drop, one `drop` function. Reference counting is
//! non-generic.

use std::alloc::{Layout, alloc, dealloc, handle_alloc_error};
use std::cell::Cell;
use std::fmt;
use std::marker::PhantomData;
use std::ptr::{self, NonNull};

/// The start of every callback allocation.
#[repr(C)]
struct Header {
    strong: Cell<usize>,
    size: usize,
    align: usize,
    /// Drops the function in place, if it needs dropping.
    drop: Option<unsafe fn(*mut Header)>,
}

/// A header followed by the function pointer to call.
#[repr(C)]
struct Prefix<IN, OUT> {
    header: Header,
    call: unsafe fn(*const Header, IN) -> OUT,
}

/// A whole allocation.
#[repr(C)]
struct CbBox<IN, OUT, F> {
    prefix: Prefix<IN, OUT>,
    f: F,
}

unsafe fn call<IN, OUT, F: Fn(IN) -> OUT>(p: *const Header, input: IN) -> OUT {
    unsafe { ((*(p as *const CbBox<IN, OUT, F>)).f)(input) }
}

unsafe fn drop_f<IN, OUT, F>(p: *mut Header) {
    unsafe { ptr::drop_in_place(&mut (*(p as *mut CbBox<IN, OUT, F>)).f) }
}

/// Allocates a `CbBox` (of any function: `call` is erased) and writes its
/// prefix.
#[inline(never)]
fn alloc_box(
    size: usize,
    align: usize,
    drop: Option<unsafe fn(*mut Header)>,
    call: *const (),
) -> NonNull<Header> {
    // SAFETY: a type's layout, of nonzero size (it contains a header).
    unsafe {
        let layout = Layout::from_size_align_unchecked(size, align);
        let Some(p) = NonNull::new(alloc(layout) as *mut Header) else {
            handle_alloc_error(layout)
        };
        let prefix = p.as_ptr() as *mut Prefix<(), ()>;
        (&raw mut (*prefix).header).write(Header {
            strong: Cell::new(1),
            size,
            align,
            drop,
        });
        // (Function pointers of any type have one layout.)
        (&raw mut (*prefix).call).cast::<*const ()>().write(call);
        p
    }
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
fn inc(p: NonNull<Header>) {
    // SAFETY: `p` is live.
    let strong = unsafe { &p.as_ref().strong };
    let n = strong.get().wrapping_add(1);
    if n == 0 {
        // As `Rc`: the count overflowed (clones were leaked). In wasm, a
        // trap, without panicking.
        std::process::abort();
    }
    strong.set(n);
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
fn dec(p: NonNull<Header>) {
    // SAFETY: `p` is live until the count reaches zero.
    unsafe {
        let header = p.as_ref();
        let strong = header.strong.get() - 1;
        header.strong.set(strong);
        if strong == 0 {
            let layout = Layout::from_size_align_unchecked(header.size, header.align);
            if let Some(drop) = header.drop {
                drop(p.as_ptr());
            }
            dealloc(p.as_ptr() as *mut u8, layout);
        }
    }
}

/// A reference-counted function, compared by identity.
pub struct Callback<IN, OUT = ()> {
    ptr: NonNull<Header>,
    #[allow(clippy::type_complexity)]
    _marker: PhantomData<(*const (), fn(IN) -> OUT)>,
}

impl<IN, OUT, F: Fn(IN) -> OUT + 'static> From<F> for Callback<IN, OUT> {
    #[inline]
    fn from(f: F) -> Self {
        let ptr = alloc_box(
            size_of::<CbBox<IN, OUT, F>>(),
            align_of::<CbBox<IN, OUT, F>>(),
            if std::mem::needs_drop::<F>() {
                Some(drop_f::<IN, OUT, F>)
            } else {
                None
            },
            call::<IN, OUT, F> as unsafe fn(*const Header, IN) -> OUT as *const (),
        );
        // SAFETY: `ptr` is a fresh `CbBox<IN, OUT, F>`, but for `f`.
        unsafe { (&raw mut (*(ptr.as_ptr() as *mut CbBox<IN, OUT, F>)).f).write(f) }
        Self {
            ptr,
            _marker: PhantomData,
        }
    }
}

impl<IN, OUT> Clone for Callback<IN, OUT> {
    #[inline]
    fn clone(&self) -> Self {
        inc(self.ptr);
        Self {
            ptr: self.ptr,
            _marker: PhantomData,
        }
    }
}

impl<IN, OUT> Drop for Callback<IN, OUT> {
    #[inline]
    fn drop(&mut self) {
        dec(self.ptr);
    }
}

/// A [`Callback`] of some type, kept to be cloned as that type again (see
/// `Scope::callback`).
pub(crate) struct AnyCallback(NonNull<Header>);

impl Clone for AnyCallback {
    fn clone(&self) -> Self {
        inc(self.0);
        Self(self.0)
    }
}

impl Drop for AnyCallback {
    fn drop(&mut self) {
        dec(self.0);
    }
}

impl<IN, OUT> Callback<IN, OUT> {
    pub(crate) fn into_any(self) -> AnyCallback {
        let any = AnyCallback(self.ptr);
        std::mem::forget(self);
        any
    }

    /// # Safety
    ///
    /// `any` must be from a `Callback<IN, OUT>` (up to lifetimes).
    pub(crate) unsafe fn from_any(any: AnyCallback) -> Self {
        let ptr = any.0;
        std::mem::forget(any);
        Self {
            ptr,
            _marker: PhantomData,
        }
    }
}

impl<IN, OUT> PartialEq for Callback<IN, OUT> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.ptr == other.ptr
    }
}

impl<IN, OUT> fmt::Debug for Callback<IN, OUT> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Callback<_>")
    }
}

impl<IN, OUT> Callback<IN, OUT> {
    /// Calls the callback.
    #[inline]
    pub fn emit(&self, value: IN) -> OUT {
        // SAFETY: every allocation starts with a `Prefix<IN, OUT>`.
        unsafe {
            let prefix = self.ptr.as_ptr() as *const Prefix<IN, OUT>;
            ((*prefix).call)(self.ptr.as_ptr(), value)
        }
    }

    /// A callback that calls this one with the input mapped through `f`.
    pub fn reform<F, T>(&self, f: F) -> Callback<T, OUT>
    where
        F: Fn(T) -> IN + 'static,
        IN: 'static,
        OUT: 'static,
    {
        let this = self.clone();
        Callback::from(move |t| this.emit(f(t)))
    }

    /// A callback that calls this one only if `f` returns `Some`.
    pub fn filter_reform<F, T>(&self, f: F) -> Callback<T, Option<OUT>>
    where
        F: Fn(T) -> Option<IN> + 'static,
        IN: 'static,
        OUT: 'static,
    {
        let this = self.clone();
        Callback::from(move |t| f(t).map(|i| this.emit(i)))
    }

    /// Reinterprets the input type.
    ///
    /// # Safety
    /// `IN` and `IN2` must be ABI-compatible (e.g. `#[repr(transparent)]`
    /// wrappers of one another).
    #[doc(hidden)]
    pub unsafe fn __cast<IN2>(self) -> Callback<IN2, OUT> {
        let ptr = self.ptr;
        std::mem::forget(self);
        Callback {
            ptr,
            _marker: PhantomData,
        }
    }
}

impl<IN: 'static, OUT: Default + 'static> Callback<IN, OUT> {
    /// A callback that does nothing.
    pub fn noop() -> Self {
        Self::from(|_| OUT::default())
    }
}

impl<IN: 'static, OUT: Default + 'static> Default for Callback<IN, OUT> {
    fn default() -> Self {
        Self::noop()
    }
}
