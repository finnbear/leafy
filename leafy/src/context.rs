//! Contexts: values provided to all descendants.

use crate::component::{BaseComponent, CompState, check_order, current, schedule, use_slot};
use crate::vdom::Html;
use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::{Rc, Weak};

pub(crate) struct ProviderCell {
    value: RefCell<Rc<dyn Any>>,
    subscribers: Subscribers,
}

/// Decides, given the new value, whether a subscriber must re-render.
type Changed = Rc<dyn Fn(&dyn Any) -> bool>;

/// A subscriber: its component, what decides whether it must re-render (if
/// not always), and, for a [`ContextHandle`], whether that still lives.
type Subscriber = (Weak<CompState>, Option<Changed>, Option<Weak<()>>);

#[derive(Default)]
struct Subscribers(RefCell<Vec<Subscriber>>);

fn live((comp, _, handle): &Subscriber) -> bool {
    comp.strong_count() > 0 && handle.as_ref().is_none_or(|h| h.strong_count() > 0)
}

impl Subscribers {
    #[inline(never)]
    fn notify(&self, value: &dyn Any) {
        let subs = self.0.borrow().clone();
        for sub @ (s, changed, _) in &subs {
            if live(sub) && changed.as_ref().is_none_or(|c| c(value)) {
                schedule(s);
            }
        }
        self.0.borrow_mut().retain(live);
    }

    fn subscribe(&self, comp: &Rc<CompState>, changed: Option<Changed>, handle: Option<Weak<()>>) {
        let mut subs = self.0.borrow_mut();
        // Drop those gone, now and then (so it's amortized O(1)), as a value
        // that never changes never notifies.
        if subs.len() >= 8 && subs.len().is_power_of_two() {
            subs.retain(live);
        }
        subs.push((Rc::downgrade(comp), changed, handle));
    }
}

/// Provides `context` to all components in `children`.
pub struct ContextProvider<T>(PhantomData<T>);

/// The properties of a [`ContextProvider`].
#[derive(PartialEq, leafy_macro::Properties)]
pub struct ContextProviderProps<T: PartialEq> {
    /// The value provided. Subscribers are notified when it changes (by
    /// `PartialEq`).
    pub context: T,
    /// The children, whose components can use the context.
    #[prop_or_default]
    pub children: Html,
}

impl<T: Clone + PartialEq + 'static> BaseComponent for ContextProvider<T> {
    type Properties = ContextProviderProps<T>;

    fn __run(props: &Self::Properties, state: &Rc<CompState>) -> Option<Html> {
        let cell = use_slot(|| {
            let cell = Rc::new(ProviderCell {
                value: RefCell::new(Rc::new(props.context.clone())),
                subscribers: Subscribers::default(),
            });
            *state.provides.borrow_mut() = Some(cell.clone());
            cell
        });
        if *cast::<T>(&**cell.value.borrow()) != props.context {
            *cell.value.borrow_mut() = Rc::new(props.context.clone());
            cell.subscribers.notify(&props.context);
        }
        Some(props.children.clone())
    }
}

/// Finds the nearest ancestor providing a context of type `type_id`.
fn find_provider(comp: &CompState, type_id: TypeId) -> Option<Rc<ProviderCell>> {
    let mut comp = comp.parent();
    while let Some(c) = comp {
        if let Some(p) = &*c.provides.borrow()
            && (**p.value.borrow()).type_id() == type_id
        {
            return Some(p.clone());
        }
        comp = c.parent();
    }
    None
}

/// The value of the nearest ancestor [`ContextProvider<T>`], re-rendering
/// when it changes.
#[inline(never)]
pub fn use_context<T: Clone + PartialEq + 'static>() -> Option<T> {
    use_context_impl(TypeId::of::<T>()).map(|value| cast::<T>(&*value).clone())
}

#[inline(never)]
fn use_context_impl(type_id: TypeId) -> Option<Rc<dyn Any>> {
    let slot = use_slot(|| {
        let comp = current();
        let provider = find_provider(&comp, type_id)?;
        provider.subscribers.subscribe(&comp, None, None);
        Some(provider)
    });
    let value = (*slot).as_ref()?.value.borrow().clone();
    // (The slot may be another type's context's.)
    check_order((*value).type_id() == type_id);
    Some(value)
}

/// What a [`use_context_selector`] keeps, of any types.
struct SelectorCell {
    provider: Option<Rc<ProviderCell>>,
    /// Whether what the last render's selector picks has changed since.
    changed: RefCell<Option<Changed>>,
}

/// The current component's next [`SelectorCell`], for the provider of type
/// `type_id`, and its value.
#[inline(never)]
fn use_selector_cell(type_id: TypeId) -> Option<(Rc<SelectorCell>, Rc<dyn Any>)> {
    let cell = use_slot(|| {
        let comp = current();
        let cell = Rc::new(SelectorCell {
            provider: find_provider(&comp, type_id),
            changed: RefCell::new(None),
        });
        if let Some(provider) = &cell.provider {
            let weak = Rc::downgrade(&cell);
            provider.subscribers.subscribe(
                &comp,
                Some(Rc::new(move |value: &dyn Any| {
                    let changed = weak.upgrade().and_then(|c| c.changed.borrow().clone());
                    changed.is_some_and(|c| c(value))
                })),
                None,
            );
        }
        cell
    });
    let value = cell.provider.as_ref()?.value.borrow().clone();
    // (The slot may be another type's context's.)
    check_order((*value).type_id() == type_id);
    Some(((*cell).clone(), value))
}

#[inline(never)]
fn set_changed(cell: Rc<SelectorCell>, changed: Changed) {
    *cell.changed.borrow_mut() = Some(changed);
}

/// As [`use_context`], but returns `selector(&context)`, and re-renders only
/// when that changes (not when other parts of the context do).
///
/// (An extension: yew has no equivalent.)
#[inline(never)]
pub fn use_context_selector<T, S, F>(selector: F) -> Option<S>
where
    T: Clone + PartialEq + 'static,
    S: Clone + PartialEq + 'static,
    F: Fn(&T) -> S + 'static,
{
    let (cell, value) = use_selector_cell(TypeId::of::<T>())?;
    let selected = selector(cast::<T>(&*value));
    let last = selected.clone();
    set_changed(
        cell,
        Rc::new(move |value: &dyn Any| selector(cast::<T>(value)) != last),
    );
    Some(selected)
}

/// The `T` that a provider of `T`s has.
#[inline(always)]
fn cast<T: 'static>(value: &dyn Any) -> &T {
    debug_assert!(value.is::<T>());
    // SAFETY: a provider is found by its value's type, and only ever has and
    // notifies of values of that type.
    unsafe { &*(value as *const dyn Any as *const T) }
}

/// Keeps a struct component subscribed to a context: see
/// [`Scope::context`](crate::Scope::context).
pub struct ContextHandle<T> {
    _alive: Rc<()>,
    _t: PhantomData<T>,
}

/// The value of the nearest ancestor of `comp` providing a `T`, calling
/// `callback` with the new value when it changes (while the returned handle
/// lives).
pub(crate) fn subscribe_context<T: Clone + PartialEq + 'static>(
    comp: &Rc<CompState>,
    callback: crate::Callback<T>,
) -> Option<(T, ContextHandle<T>)> {
    let provider = find_provider(comp, TypeId::of::<T>())?;
    let alive = Rc::new(());
    provider.subscribers.subscribe(
        comp,
        Some(Rc::new(move |value: &dyn Any| {
            callback.emit(cast::<T>(value).clone());
            // (The callback decides whether to re-render.)
            false
        })),
        // (Dropped with the handle.)
        Some(Rc::downgrade(&alive)),
    );
    let value = provider.value.borrow().clone();
    Some((
        cast::<T>(&*value).clone(),
        ContextHandle {
            _alive: alive,
            _t: PhantomData,
        },
    ))
}
