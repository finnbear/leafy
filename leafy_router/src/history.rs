//! Session history: the browser's, in its URL's path or (by the feature `hash`)
//! its fragment, or one kept in memory.

#[cfg(feature = "state")]
use std::any::Any;
use std::borrow::Cow;
use std::cell::RefCell;
use std::fmt;
use std::rc::{Rc, Weak};

use gloo::events::EventListener;
use gloo::utils::window;
use wasm_bindgen::{JsValue, UnwrapThrowExt};

#[cfg(feature = "query")]
use crate::query::{with_query, FromQuery, ToQuery};
#[cfg(feature = "query")]
pub use crate::query::{HistoryError, HistoryResult};

/// What an entry holds besides its URL.
#[doc(hidden)]
#[cfg(feature = "state")]
pub type EntryState = Option<Rc<dyn Any>>;
#[doc(hidden)]
#[cfg(not(feature = "state"))]
pub type EntryState = ();

/// A session history, as [`AnyHistory`] and each of what it may be are.
pub trait History: Clone + PartialEq {
    /// How many entries it has.
    fn len(&self) -> usize;

    /// Never: there's always the current entry.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Goes back an entry.
    fn back(&self) {
        self.go(-1);
    }

    /// Goes forward an entry.
    fn forward(&self) {
        self.go(1);
    }

    /// Goes by `delta` entries: back if it's negative.
    fn go(&self, delta: isize);

    /// What every `push…` and `replace…` does.
    #[doc(hidden)]
    fn navigate(&self, url: &str, replace: bool, state: EntryState);

    /// Adds an entry after the current one, in place of any after it.
    fn push<'a>(&self, route: impl Into<Cow<'a, str>>) {
        self.navigate(&route.into(), false, Default::default());
    }

    /// Replaces the current entry.
    fn replace<'a>(&self, route: impl Into<Cow<'a, str>>) {
        self.navigate(&route.into(), true, Default::default());
    }

    /// [`Self::push`] with a state, for [`Location::state`].
    #[cfg(feature = "state")]
    fn push_with_state<'a, T: 'static>(&self, route: impl Into<Cow<'a, str>>, state: T) {
        self.navigate(&route.into(), false, Some(Rc::new(state)));
    }

    /// [`Self::replace`] with a state, for [`Location::state`].
    #[cfg(feature = "state")]
    fn replace_with_state<'a, T: 'static>(&self, route: impl Into<Cow<'a, str>>, state: T) {
        self.navigate(&route.into(), true, Some(Rc::new(state)));
    }

    /// [`Self::push`] with a query.
    #[cfg(feature = "query")]
    fn push_with_query<'a, Q: ToQuery>(
        &self,
        route: impl Into<Cow<'a, str>>,
        query: Q,
    ) -> HistoryResult<(), Q::Error> {
        self.push(with_query(&route.into(), &query.to_query()?));
        Ok(())
    }

    /// [`Self::replace`] with a query.
    #[cfg(feature = "query")]
    fn replace_with_query<'a, Q: ToQuery>(
        &self,
        route: impl Into<Cow<'a, str>>,
        query: Q,
    ) -> HistoryResult<(), Q::Error> {
        self.replace(with_query(&route.into(), &query.to_query()?));
        Ok(())
    }

    /// [`Self::push`] with both.
    #[cfg(all(feature = "query", feature = "state"))]
    fn push_with_query_and_state<'a, Q: ToQuery, T: 'static>(
        &self,
        route: impl Into<Cow<'a, str>>,
        query: Q,
        state: T,
    ) -> HistoryResult<(), Q::Error> {
        self.push_with_state(with_query(&route.into(), &query.to_query()?), state);
        Ok(())
    }

    /// [`Self::replace`] with both.
    #[cfg(all(feature = "query", feature = "state"))]
    fn replace_with_query_and_state<'a, Q: ToQuery, T: 'static>(
        &self,
        route: impl Into<Cow<'a, str>>,
        query: Q,
        state: T,
    ) -> HistoryResult<(), Q::Error> {
        self.replace_with_state(with_query(&route.into(), &query.to_query()?), state);
        Ok(())
    }

    /// Calls `callback` whenever the location changes, until what's returned
    /// is dropped.
    fn listen<CB: Fn() + 'static>(&self, callback: CB) -> HistoryListener {
        self.listen_dyn(Rc::new(callback))
    }

    /// [`Self::listen`], compiled once.
    #[doc(hidden)]
    fn listen_dyn(&self, callback: Rc<dyn Fn()>) -> HistoryListener;

    /// Where it is now.
    fn location(&self) -> Location;
}

/// Where a history is.
#[derive(Clone, Debug)]
pub struct Location {
    path: Rc<str>,
    query_str: Rc<str>,
    hash: Rc<str>,
    #[cfg(feature = "state")]
    id: Option<u32>,
    #[cfg(feature = "state")]
    state: EntryState,
}

impl Location {
    pub fn path(&self) -> &str {
        &self.path
    }

    /// With its `?`, if it's not empty.
    pub fn query_str(&self) -> &str {
        &self.query_str
    }

    /// The query, parsed as `T`.
    #[cfg(feature = "query")]
    pub fn query<T: FromQuery>(&self) -> HistoryResult<T::Target, T::Error> {
        T::from_query(self.query_str().strip_prefix('?').unwrap_or(""))
    }

    /// With its `#`, if it's not empty.
    pub fn hash(&self) -> &str {
        &self.hash
    }

    /// The entry's id, if it was made by a [`History`].
    #[cfg(feature = "state")]
    pub fn id(&self) -> Option<u32> {
        self.id
    }

    /// The state the entry was given, if it was, as a `T`, since the page
    /// loaded.
    #[cfg(feature = "state")]
    pub fn state<T: 'static>(&self) -> Option<Rc<T>> {
        self.state.clone()?.downcast().ok()
    }

    /// Of a `/path?query#hash`.
    fn parse(url: &str) -> Self {
        assert_absolute(url);
        let (url, hash) = url.split_at(url.find('#').unwrap_or(url.len()));
        let (path, query) = url.split_at(url.find('?').unwrap_or(url.len()));
        Self {
            path: path.into(),
            query_str: query.into(),
            hash: hash.into(),
            #[cfg(feature = "state")]
            id: None,
            #[cfg(feature = "state")]
            state: None,
        }
    }

    /// With an id of its own, and `state`.
    #[cfg_attr(not(feature = "state"), allow(unused_mut, unused_variables))]
    fn entry(url: &str, state: EntryState) -> Self {
        let mut location = Self::parse(url);
        #[cfg(feature = "state")]
        {
            location.id = Some(new_id());
            location.state = state;
        }
        location
    }
}

/// Whether they're of one URL (and entry, if they have ids).
impl PartialEq for Location {
    fn eq(&self, other: &Self) -> bool {
        #[cfg(feature = "state")]
        if self.id != other.id {
            return false;
        }
        self.path == other.path && self.query_str == other.query_str && self.hash == other.hash
    }
}

fn assert_absolute(path: &str) {
    assert!(path.starts_with('/'), "relative path");
}

/// For an entry. The first is random, as the browser keeps entries, and so
/// their ids, when the page loads anew, but their states are gone.
#[cfg(feature = "state")]
fn new_id() -> u32 {
    use std::cell::Cell;
    thread_local! {
        #[cfg(all(target_arch = "wasm32", not(target_os = "wasi")))]
        static NEXT: Cell<u32> =
            Cell::new((js_sys::Math::random() * f64::from(u32::MAX)) as u32);
        #[cfg(not(all(target_arch = "wasm32", not(target_os = "wasi"))))]
        static NEXT: Cell<u32> = const { Cell::new(0) };
    }
    NEXT.with(|next| next.replace(next.get().wrapping_add(1)))
}

/// Keeps what [`History::listen`] was given until dropped.
#[must_use = "the listener is removed when `HistoryListener` is dropped"]
pub struct HistoryListener {
    _callback: Rc<dyn Fn()>,
}

impl fmt::Debug for HistoryListener {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HistoryListener")
    }
}

#[derive(Clone, Default)]
#[allow(clippy::type_complexity)]
struct Listeners(Rc<RefCell<Vec<Weak<dyn Fn()>>>>);

impl Listeners {
    fn listen(&self, callback: Rc<dyn Fn()>) -> HistoryListener {
        self.0.borrow_mut().push(Rc::downgrade(&callback));
        HistoryListener {
            _callback: callback,
        }
    }

    fn notify(&self) {
        let callbacks: Vec<_> = {
            let mut listeners = self.0.borrow_mut();
            listeners.retain(|listener| listener.strong_count() > 0);
            listeners.iter().filter_map(Weak::upgrade).collect()
        };
        for callback in callbacks {
            callback();
        }
    }
}

/// The browser's session history. There is one: every clone, and every
/// [`Self::new`], is it.
#[derive(Clone)]
pub struct BrowserHistory {
    inner: web_sys::History,
    listeners: Listeners,
    /// By their entries' ids.
    #[cfg(feature = "state")]
    states: Rc<RefCell<std::collections::HashMap<u32, Rc<dyn Any>>>>,
}

impl BrowserHistory {
    pub fn new() -> Self {
        thread_local! {
            static HISTORY: (BrowserHistory, EventListener) = {
                let history = BrowserHistory {
                    inner: window().history().expect_throw("no history"),
                    listeners: Listeners::default(),
                    #[cfg(feature = "state")]
                    states: Rc::default(),
                };
                let listeners = history.listeners.clone();
                let popped = EventListener::new(&window(), "popstate", move |_| listeners.notify());
                (history, popped)
            };
        }
        HISTORY.with(|(history, _)| history.clone())
    }

    /// What the browser keeps of an entry: its id, as gloo-history has it.
    #[cfg(feature = "state")]
    fn keep(&self, state: EntryState) -> JsValue {
        let id = new_id();
        if let Some(state) = state {
            self.states.borrow_mut().insert(id, state);
        }
        let kept = js_sys::Object::new();
        for (key, value) in [("id", id.into()), ("kind", STATE_KIND.into())] {
            js_sys::Reflect::set(&kept, &key.into(), &value).expect_throw("a plain object");
        }
        kept.into()
    }

    #[cfg(not(feature = "state"))]
    fn keep(&self, (): EntryState) -> JsValue {
        JsValue::NULL
    }

    /// The current entry's id, if [`Self::keep`] gave it one.
    #[cfg(feature = "state")]
    fn id(&self) -> Option<u32> {
        let kept = self.inner.state().ok()?;
        let get = |key: &str| js_sys::Reflect::get(&kept, &key.into()).ok();
        (get("kind")?.as_string()? == STATE_KIND).then_some(get("id")?.as_f64()? as u32)
    }
}

#[cfg(feature = "state")]
const STATE_KIND: &str = "gloo_history_state";

impl Default for BrowserHistory {
    fn default() -> Self {
        Self::new()
    }
}

impl PartialEq for BrowserHistory {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl fmt::Debug for BrowserHistory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BrowserHistory")
    }
}

impl History for BrowserHistory {
    fn len(&self) -> usize {
        self.inner.length().expect_throw("length") as usize
    }

    /// (Notifies by `popstate`.)
    fn go(&self, delta: isize) {
        self.inner.go_with_delta(delta as i32).expect_throw("go");
    }

    fn navigate(&self, url: &str, replace: bool, state: EntryState) {
        let (state, url) = (&self.keep(state), Some(url));
        if replace {
            self.inner.replace_state_with_url(state, "", url)
        } else {
            self.inner.push_state_with_url(state, "", url)
        }
        .expect_throw("failed to navigate");
        self.listeners.notify();
    }

    fn listen_dyn(&self, callback: Rc<dyn Fn()>) -> HistoryListener {
        self.listeners.listen(callback)
    }

    fn location(&self) -> Location {
        let location = window().location();
        #[cfg(feature = "state")]
        let id = self.id();
        Location {
            path: location.pathname().unwrap_throw().into(),
            query_str: location.search().unwrap_throw().into(),
            hash: location.hash().unwrap_throw().into(),
            #[cfg(feature = "state")]
            id,
            #[cfg(feature = "state")]
            state: id.and_then(|id| self.states.borrow().get(&id).cloned()),
        }
    }
}

/// The browser's, with where it is in the URL's `#` fragment, which a server
/// isn't sent. Its paths start with `/`.
#[cfg(feature = "hash")]
#[derive(Clone, PartialEq)]
pub struct HashHistory {
    inner: BrowserHistory,
}

#[cfg(feature = "hash")]
impl HashHistory {
    /// Goes to `#/` if the fragment isn't a path.
    pub fn new() -> Self {
        let history = Self {
            inner: BrowserHistory::new(),
        };
        if !history.inner.location().hash().starts_with("#/") {
            history.replace("/");
        }
        history
    }

    fn url() -> web_sys::Url {
        let href = window().location().href().unwrap_throw();
        web_sys::Url::new(&href).unwrap_throw()
    }
}

#[cfg(feature = "hash")]
impl Default for HashHistory {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "hash")]
impl fmt::Debug for HashHistory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HashHistory")
    }
}

#[cfg(feature = "hash")]
impl History for HashHistory {
    fn len(&self) -> usize {
        self.inner.len()
    }

    fn go(&self, delta: isize) {
        self.inner.go(delta);
    }

    fn navigate(&self, path: &str, replace: bool, state: EntryState) {
        assert_absolute(path);
        // (Not just `#…`, which would be of `<base>`'s URL.)
        let url = Self::url();
        url.set_hash(path);
        self.inner.navigate(&url.href(), replace, state);
    }

    fn listen_dyn(&self, callback: Rc<dyn Fn()>) -> HistoryListener {
        self.inner.listen_dyn(callback)
    }

    fn location(&self) -> Location {
        let location = self.inner.location();
        // A fragment someone typed may not be a path, nor encoded as one.
        let path = location.hash().trim_start_matches(['#', '/']);
        let url = Self::url();
        url.set_hash("");
        url.set_search("");
        url.set_pathname("/");
        let url = web_sys::Url::new_with_base(&format!("/{path}"), &url.href()).unwrap_throw();
        Location {
            path: url.pathname().into(),
            query_str: url.search().into(),
            hash: url.hash().into(),
            ..location
        }
    }
}

/// A history of its own, which the browser doesn't show. Clones share it.
#[derive(Clone)]
pub struct MemoryHistory {
    /// Every entry, and which it's at.
    entries: Rc<RefCell<(Vec<Location>, usize)>>,
    listeners: Listeners,
}

impl MemoryHistory {
    /// Starts at `/`.
    pub fn new() -> Self {
        Self {
            entries: Rc::new(RefCell::new((
                vec![Location::entry("/", Default::default())],
                0,
            ))),
            listeners: Listeners::default(),
        }
    }

    /// At the last of `entries`, or `/` if there are none.
    pub fn with_entries<'a>(entries: impl IntoIterator<Item = impl Into<Cow<'a, str>>>) -> Self {
        let history = Self::new();
        for (i, entry) in entries.into_iter().enumerate() {
            history.navigate(&entry.into(), i == 0, Default::default());
        }
        history
    }
}

impl Default for MemoryHistory {
    fn default() -> Self {
        Self::new()
    }
}

/// Whether one is a clone of the other.
impl PartialEq for MemoryHistory {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.entries, &other.entries)
    }
}

impl fmt::Debug for MemoryHistory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MemoryHistory")
    }
}

impl History for MemoryHistory {
    fn len(&self) -> usize {
        self.entries.borrow().0.len()
    }

    fn go(&self, delta: isize) {
        {
            let (entries, at) = &mut *self.entries.borrow_mut();
            *at = at.saturating_add_signed(delta).min(entries.len() - 1);
        }
        self.listeners.notify();
    }

    fn navigate(&self, url: &str, replace: bool, state: EntryState) {
        {
            let (entries, at) = &mut *self.entries.borrow_mut();
            let entry = Location::entry(url, state);
            if replace {
                entries[*at] = entry;
            } else {
                *at += 1;
                entries.truncate(*at);
                entries.push(entry);
            }
        }
        self.listeners.notify();
    }

    fn listen_dyn(&self, callback: Rc<dyn Fn()>) -> HistoryListener {
        self.listeners.listen(callback)
    }

    fn location(&self) -> Location {
        let (entries, at) = &*self.entries.borrow();
        entries[*at].clone()
    }
}

/// Any of them.
#[derive(Clone, Debug, PartialEq)]
pub enum AnyHistory {
    Browser(BrowserHistory),
    #[cfg(feature = "hash")]
    Hash(HashHistory),
    Memory(MemoryHistory),
}

/// `$body` with `$history` being whichever `$any` is.
macro_rules! whichever {
    ($any:expr, $history:ident => $body:expr) => {
        match $any {
            AnyHistory::Browser($history) => $body,
            #[cfg(feature = "hash")]
            AnyHistory::Hash($history) => $body,
            AnyHistory::Memory($history) => $body,
        }
    };
}

impl History for AnyHistory {
    fn len(&self) -> usize {
        whichever!(self, history => history.len())
    }

    fn go(&self, delta: isize) {
        whichever!(self, history => history.go(delta))
    }

    fn navigate(&self, url: &str, replace: bool, state: EntryState) {
        whichever!(self, history => history.navigate(url, replace, state))
    }

    fn listen_dyn(&self, callback: Rc<dyn Fn()>) -> HistoryListener {
        whichever!(self, history => history.listen_dyn(callback))
    }

    fn location(&self) -> Location {
        whichever!(self, history => history.location())
    }
}

impl From<BrowserHistory> for AnyHistory {
    fn from(history: BrowserHistory) -> Self {
        Self::Browser(history)
    }
}

#[cfg(feature = "hash")]
impl From<HashHistory> for AnyHistory {
    fn from(history: HashHistory) -> Self {
        Self::Hash(history)
    }
}

impl From<MemoryHistory> for AnyHistory {
    fn from(history: MemoryHistory) -> Self {
        Self::Memory(history)
    }
}
