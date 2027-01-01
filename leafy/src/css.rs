//! Stylesheets written at compile time by [`css!`](crate::css) and
//! [`global_css!`](crate::global_css), put on the page the first time
//! they're needed: nothing is parsed or hashed at runtime.
//!
//! A stylesheet can't contain `</style`, which would end its `<style>`:
//!
//! ```compile_fail
//! leafy::css!("&::after { content: \"</style>\"; }");
//! ```

use crate::{Classes, IntoPropValue};
#[cfg(not(target_arch = "wasm32"))]
use std::cell::RefCell;
#[cfg(target_arch = "wasm32")]
use std::sync::atomic::{AtomicPtr, Ordering};

/// A [`css!`](crate::css) class. Its stylesheet goes on the page when it
/// first becomes one of an element's [`Classes`], not where the macro is
/// written, so stylesheets land in the order they're first used.
#[derive(Clone, Copy)]
pub struct CssClass(&'static Css);

impl CssClass {
    #[doc(hidden)]
    pub const fn __new(css: &'static Css) -> Self {
        Self(css)
    }

    /// The stylesheet.
    pub fn css(&self) -> &'static Css {
        self.0
    }
}

impl From<CssClass> for Classes {
    fn from(class: CssClass) -> Self {
        #[allow(unused_mut)]
        let mut classes = Classes::from(class.0.register());
        #[cfg(not(target_arch = "wasm32"))]
        {
            classes.css = Some(Box::new(vec![class.0]));
        }
        classes
    }
}

impl IntoPropValue<Classes> for CssClass {
    fn into_prop_value(self) -> Classes {
        self.into()
    }
}

impl IntoPropValue<Option<Classes>> for CssClass {
    fn into_prop_value(self) -> Option<Classes> {
        Some(self.into())
    }
}

/// A stylesheet from [`css!`](crate::css) or
/// [`global_css!`](crate::global_css): its CSS, and the class its rules are
/// scoped to.
#[cfg(not(target_arch = "wasm32"))]
pub struct Css {
    /// Empty for a global stylesheet.
    class: &'static str,
    css: &'static str,
}

/// A stylesheet from [`css!`](crate::css) or
/// [`global_css!`](crate::global_css).
#[cfg(target_arch = "wasm32")]
pub struct Css {
    /// Its CSS, with `\u{1}` for the class its rules are scoped to.
    css: &'static str,
    /// The class, once it's on the page, which also numbers it.
    class: AtomicPtr<String>,
    /// If it's on the page, the stylesheet put on the page before it (see
    /// `ADDED`).
    next: AtomicPtr<Css>,
}

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    /// The stylesheets used so far by the server render in progress on this
    /// thread, if it collects them.
    static RENDERING: RefCell<Option<Vec<&'static Css>>> = const { RefCell::new(None) };
}

#[cfg(target_arch = "wasm32")]
impl Css {
    #[doc(hidden)]
    pub const fn __new(css: &'static str) -> Self {
        Self {
            css,
            class: AtomicPtr::new(std::ptr::null_mut()),
            next: AtomicPtr::new(std::ptr::null_mut()),
        }
    }

    /// Puts the stylesheet on the page, the first time, and returns its
    /// class (empty for a global stylesheet).
    ///
    /// It goes in a `<style>` of its own at the end of `<head>`, unless the
    /// same stylesheet (another `css!` of the same rules) is already there.
    pub fn register(&'static self) -> &'static str {
        // SAFETY: null or leaked (by `add_once`).
        match unsafe { self.class.load(Ordering::Relaxed).as_ref() } {
            Some(class) => class,
            None => add_once(self),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Css {
    #[doc(hidden)]
    pub const fn __new(class: &'static str, css: &'static str) -> Self {
        Self { class, css }
    }

    /// Returns the stylesheet's class (empty for a global stylesheet). Called
    /// while rendering, it's one of the render's [`RenderedCss`]; otherwise,
    /// this does nothing else on a server.
    pub fn register(&'static self) -> &'static str {
        note(std::slice::from_ref(&self));
        self.class
    }

    /// The class its rules are scoped to; empty for a global stylesheet.
    pub fn class(&self) -> &'static str {
        self.class
    }

    /// The (minified) CSS.
    pub fn css(&self) -> &'static str {
        self.css
    }
}

/// The stylesheet put on the page last, the start of a list of those on the
/// page (through their `next`), or null. (A list through the `static`s
/// themselves needs no allocation.)
#[cfg(target_arch = "wasm32")]
static ADDED: AtomicPtr<Css> = AtomicPtr::new(std::ptr::null_mut());

/// Puts `css` on the page, unless the same stylesheet (another `css!` or
/// `global_css!` of the same rules) is already there, and returns its class.
/// (Once per `Css`.)
#[cfg(target_arch = "wasm32")]
#[inline(never)]
fn add_once(css: &'static Css) -> &'static str {
    let first = ADDED.load(Ordering::Relaxed);
    let mut p = first;
    let mut number = 0;
    // SAFETY: the list only ever holds `&'static Css`s.
    while let Some(other) = unsafe { p.as_ref() } {
        if other.css == css.css {
            css.class
                .store(other.class.load(Ordering::Relaxed), Ordering::Relaxed);
            return css.register();
        }
        number += 1;
        p = other.next.load(Ordering::Relaxed);
    }
    let class = if css.css.contains('\u{1}') {
        format!("sc-{number}")
    } else {
        String::new()
    };
    crate::dom::add_style(&css.css.replace('\u{1}', &class));
    css.class
        .store(Box::into_raw(Box::new(class)), Ordering::Relaxed);
    css.next.store(first, Ordering::Relaxed);
    ADDED.store(css as *const Css as *mut Css, Ordering::Relaxed);
    css.register()
}

/// Whether `a` and `b` are the same stylesheet: the same `Css`, or another
/// `css!` (or `global_css!`) of the same rules.
#[cfg(not(target_arch = "wasm32"))]
fn same(a: &Css, b: &Css) -> bool {
    std::ptr::eq(a, b) || (a.class == b.class && a.css == b.css)
}

/// The stylesheets a server render used (see
/// [`ServerRenderer::render_with_css`](crate::ServerRenderer::render_with_css)),
/// in the order they were first used, each once.
///
/// Those of the [`css!`](crate::css) classes in its output, wherever their
/// [`Html`](crate::Html) was built (in properties, or cached from an earlier
/// render), and any stylesheet registered while rendering (as a
/// [`global_css!`](crate::global_css) is).
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Default)]
pub struct RenderedCss(Vec<&'static Css>);

#[cfg(not(target_arch = "wasm32"))]
impl RenderedCss {
    /// Appends each stylesheet as a `<style>` to `out`, in order (for the
    /// page's `<head>`).
    pub fn write_styles(&self, out: &mut String) {
        for css in &self.0 {
            out.push_str("<style>");
            out.push_str(css.css);
            out.push_str("</style>");
        }
    }

    /// Each stylesheet as a `<style>`, in order (for the page's `<head>`).
    pub fn styles(&self) -> String {
        let mut out = String::new();
        self.write_styles(&mut out);
        out
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl std::ops::Deref for RenderedCss {
    type Target = [&'static Css];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl IntoIterator for RenderedCss {
    type Item = &'static Css;
    type IntoIter = std::vec::IntoIter<&'static Css>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl<'a> IntoIterator for &'a RenderedCss {
    type Item = &'a &'static Css;
    type IntoIter = std::slice::Iter<'a, &'static Css>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// Adds those of `from` not yet in `into` to it, in order.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn merge(into: &mut Vec<&'static Css>, from: &[&'static Css]) {
    for &css in from {
        if !into.iter().any(|other| same(other, css)) {
            into.push(css);
        }
    }
}

/// Notes that the render in progress, if it collects stylesheets, used
/// `css`.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn note(css: &[&'static Css]) {
    RENDERING.with_borrow_mut(|rendering| {
        if let Some(rendering) = rendering {
            merge(rendering, css);
        }
    });
}

/// Runs `f`, collecting the stylesheets used meanwhile. (Those of a render
/// within it are also an enclosing collection's.)
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn collect<R>(f: impl FnOnce() -> R) -> (R, RenderedCss) {
    /// Restores the enclosing collection, also if `f` panics.
    struct Restore(Option<Vec<&'static Css>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let outer = self.0.take();
            let inner = RENDERING.replace(outer);
            if let Some(inner) = inner {
                note(&inner);
            }
        }
    }
    let restore = Restore(RENDERING.replace(Some(Vec::new())));
    let r = f();
    let css = RENDERING.take().unwrap_or_default();
    drop(restore);
    note(&css);
    (r, RenderedCss(css))
}
