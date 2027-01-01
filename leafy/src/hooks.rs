//! Hooks, as yew's.
//!
//! Each public hook is a thin generic wrapper that erases its closure
//! argument and calls an out-of-line function generic only over the state
//! type, so a call site costs little more than a call.

use crate::component::{
    CompState, Destroy, Thunk, check_order, current, on_destroy, push_effect, schedule, use_slot,
};
use crate::{Callback, NodeRef};
use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::fmt;
use std::marker::PhantomData;
use std::mem::ManuallyDrop;
use std::ops::Deref;
use std::rc::{Rc, Weak};

fn current_weak() -> Weak<CompState> {
    Rc::downgrade(&current())
}

/// Erases a `FnOnce() -> T` into a [`Thunk`].
macro_rules! once {
    ($f:expr) => {
        Thunk::new(&mut Some(move |()| ($f)()))
    };
}

// ---------------------------------------------------------------- use_state

/// A [`use_state`]'s, of any type: everything but making and reading its
/// values is one copy of code.
struct StateCell {
    value: RefCell<Rc<dyn Any>>,
    comp: Weak<CompState>,
    eq: Option<EqAny>,
    /// The function that made the first value ([`Thunk::function`]).
    made_by: *const (),
}

/// Whether two values of the type it was made for are equal.
type EqAny = unsafe fn(*const (), *const ()) -> bool;

unsafe fn eq_any<T: PartialEq>(a: *const (), b: *const ()) -> bool {
    // SAFETY: the caller has two `T`s.
    unsafe { *(a as *const T) == *(b as *const T) }
}

/// The value's address, without its type.
fn data(value: &Rc<dyn Any>) -> *const () {
    Rc::as_ptr(value) as *const ()
}

impl StateCell {
    #[inline(never)]
    fn set(&self, value: Rc<dyn Any>) {
        // SAFETY: values of a cell are of one type, which its `eq` is for.
        if let Some(eq) = self.eq
            && unsafe { eq(data(&self.value.borrow()), data(&value)) }
        {
            return;
        }
        let old = self.value.replace(value);
        schedule(&self.comp);
        drop(old);
    }
}

#[inline(never)]
fn set_state<T: 'static>(cell: &StateCell, value: T) {
    cell.set(Rc::new(value));
}

/// The handle returned by [`use_state`]: dereferences to the value as of the
/// render it was returned by.
pub struct UseStateHandle<T> {
    inner: ManuallyDrop<Rc<StateHandle>>,
    _marker: PhantomData<Rc<T>>,
}

struct StateHandle {
    /// Of `value`.
    data: *const (),
    _value: Rc<dyn Any>,
    cell: Rc<StateCell>,
}

// Out of line, as handles are cloned into and dropped with many closures.
#[cfg_attr(target_arch = "wasm32", inline(never))]
fn clone_handle(handle: &Rc<StateHandle>) -> Rc<StateHandle> {
    handle.clone()
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
fn drop_handle(_: Rc<StateHandle>) {}

impl<T> Clone for UseStateHandle<T> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            inner: ManuallyDrop::new(clone_handle(&self.inner)),
            _marker: PhantomData,
        }
    }
}

impl<T> Drop for UseStateHandle<T> {
    #[inline]
    fn drop(&mut self) {
        // SAFETY: dropped once, here.
        drop_handle(unsafe { ManuallyDrop::take(&mut self.inner) })
    }
}

impl<T> Deref for UseStateHandle<T> {
    type Target = T;
    #[inline]
    fn deref(&self) -> &T {
        // SAFETY: a `T` (see `use_state_impl`) that `_value` keeps alive.
        unsafe { &*(self.inner.data as *const T) }
    }
}

impl<T: PartialEq> PartialEq for UseStateHandle<T> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl<T: fmt::Debug> fmt::Debug for UseStateHandle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

impl<T: fmt::Display> fmt::Display for UseStateHandle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

impl<T: 'static> UseStateHandle<T> {
    /// Replaces the value and re-renders.
    #[inline]
    pub fn set(&self, value: T) {
        set_state(&self.inner.cell, value);
    }

    /// A [`UseStateSetter`] for this state.
    pub fn setter(&self) -> UseStateSetter<T> {
        UseStateSetter {
            cell: self.inner.cell.clone(),
            _marker: PhantomData,
        }
    }
}

/// Sets the value of a [`use_state`] without being able to read it.
pub struct UseStateSetter<T> {
    cell: Rc<StateCell>,
    _marker: PhantomData<fn(T)>,
}

impl<T> Clone for UseStateSetter<T> {
    #[inline]
    fn clone(&self) -> Self {
        #[inline(never)]
        fn clone(cell: &Rc<StateCell>) -> Rc<StateCell> {
            cell.clone()
        }
        Self {
            cell: clone(&self.cell),
            _marker: PhantomData,
        }
    }
}

impl<T> PartialEq for UseStateSetter<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.cell, &other.cell)
    }
}

impl<T: 'static> UseStateSetter<T> {
    /// Replaces the value and re-renders.
    #[inline]
    pub fn set(&self, value: T) {
        set_state(&self.cell, value);
    }
}

/// `init` makes the first value.
#[inline(never)]
fn use_state_impl(init: Thunk<'_, (), Rc<dyn Any>>, eq: Option<EqAny>) -> Rc<StateHandle> {
    let made_by = init.function();
    let mut init = Some(init);
    let cell = use_slot(|| StateCell {
        value: RefCell::new(init.take().unwrap().call(())),
        comp: current_weak(),
        eq,
        made_by,
    });
    let value = cell.value.borrow().clone();
    // The slot must not be another type's state's: `UseStateHandle::deref`
    // relies on it. One function makes values of one type, so the type is
    // looked at (by making another) only if it's another function's.
    if cell.made_by != made_by
        && let Some(init) = init
    {
        check_order((*value).type_id() == (*init.call(())).type_id());
    }
    Rc::new(StateHandle {
        data: data(&value),
        _value: value,
        cell,
    })
}

macro_rules! use_state {
    ($init:expr, $eq:expr) => {
        UseStateHandle {
            inner: ManuallyDrop::new(use_state_impl(
                Thunk::new(&mut Some(move |()| Rc::new($init()) as Rc<dyn Any>)),
                $eq,
            )),
            _marker: PhantomData,
        }
    };
}

/// State that re-renders the component when set.
#[inline]
pub fn use_state<T: 'static, F: FnOnce() -> T>(init: F) -> UseStateHandle<T> {
    use_state!(init, None)
}

/// As [`use_state`], but setting an equal value does nothing.
#[inline]
pub fn use_state_eq<T: PartialEq + 'static, F: FnOnce() -> T>(init: F) -> UseStateHandle<T> {
    use_state!(init, Some(eq_any::<T>))
}

// -------------------------------------------------------------- use_reducer

/// State changed by actions.
pub trait Reducible {
    /// What changes the state.
    type Action;
    /// The state after `action`. Returning `self` (the same `Rc`) does not
    /// re-render.
    fn reduce(self: Rc<Self>, action: Self::Action) -> Rc<Self>;
}

struct ReducerCell<R> {
    value: RefCell<Rc<R>>,
    comp: Weak<CompState>,
    eq: Option<fn(&R, &R) -> bool>,
}

impl<R: Reducible + 'static> ReducerCell<R> {
    #[inline(never)]
    fn dispatch(&self, action: R::Action) {
        let cur = self.value.borrow().clone();
        let next = cur.clone().reduce(action);
        let changed = !Rc::ptr_eq(&cur, &next) && !self.eq.is_some_and(|eq| eq(&cur, &next));
        if changed {
            *self.value.borrow_mut() = next;
            schedule(&self.comp);
        }
    }
}

/// The handle returned by [`use_reducer`]: dereferences to the state as of
/// the render it was returned by.
pub struct UseReducerHandle<R> {
    value: Rc<R>,
    cell: Rc<ReducerCell<R>>,
}

impl<R> Clone for UseReducerHandle<R> {
    #[inline(never)]
    fn clone(&self) -> Self {
        Self {
            value: self.value.clone(),
            cell: self.cell.clone(),
        }
    }
}

impl<R> Deref for UseReducerHandle<R> {
    type Target = R;
    fn deref(&self) -> &R {
        &self.value
    }
}

impl<R: PartialEq> PartialEq for UseReducerHandle<R> {
    fn eq(&self, other: &Self) -> bool {
        *self.value == *other.value
    }
}

impl<R: Reducible + 'static> UseReducerHandle<R> {
    /// Applies `action` to the state, re-rendering if it changed.
    pub fn dispatch(&self, action: R::Action) {
        self.cell.dispatch(action);
    }

    /// A [`UseReducerDispatcher`] for this state.
    pub fn dispatcher(&self) -> UseReducerDispatcher<R> {
        UseReducerDispatcher {
            cell: self.cell.clone(),
        }
    }
}

/// Dispatches actions to a [`use_reducer`] without being able to read its
/// state.
pub struct UseReducerDispatcher<R> {
    cell: Rc<ReducerCell<R>>,
}

impl<R> Clone for UseReducerDispatcher<R> {
    #[inline(never)]
    fn clone(&self) -> Self {
        Self {
            cell: self.cell.clone(),
        }
    }
}

impl<R> PartialEq for UseReducerDispatcher<R> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.cell, &other.cell)
    }
}

impl<R: Reducible + 'static> UseReducerDispatcher<R> {
    /// Applies `action` to the state, re-rendering if it changed.
    pub fn dispatch(&self, action: R::Action) {
        self.cell.dispatch(action);
    }

    /// A callback that dispatches its input.
    pub fn to_callback(&self) -> Callback<R::Action> {
        let cell = self.cell.clone();
        Callback::from(move |a| cell.dispatch(a))
    }
}

#[inline(never)]
fn use_reducer_impl<R: Reducible + 'static>(
    init: Thunk<'_, (), R>,
    eq: Option<fn(&R, &R) -> bool>,
) -> UseReducerHandle<R> {
    let cell = use_slot(|| ReducerCell {
        value: RefCell::new(Rc::new(init.call(()))),
        comp: current_weak(),
        eq,
    });
    let value = cell.value.borrow().clone();
    UseReducerHandle { value, cell }
}

/// State changed by dispatching actions to a [`Reducible`]. Re-renders
/// unless [`Reducible::reduce`] returns the same `Rc`.
#[inline]
pub fn use_reducer<R: Reducible + 'static, F: FnOnce() -> R>(init: F) -> UseReducerHandle<R> {
    use_reducer_impl(once!(init), None)
}

/// As [`use_reducer`], but an action that results in an equal state does
/// nothing.
#[inline]
pub fn use_reducer_eq<R: Reducible + PartialEq + 'static, F: FnOnce() -> R>(
    init: F,
) -> UseReducerHandle<R> {
    use_reducer_impl(once!(init), Some(R::eq))
}

// ------------------------------------------------------------- simple hooks

#[inline(never)]
fn use_mut_ref_impl<T: 'static>(init: Thunk<'_, (), T>) -> Rc<RefCell<T>> {
    use_slot(|| RefCell::new(init.call(())))
}

/// A mutable value that persists across renders without causing them.
#[inline]
pub fn use_mut_ref<T: 'static, F: FnOnce() -> T>(init: F) -> Rc<RefCell<T>> {
    use_mut_ref_impl(once!(init))
}

#[inline(never)]
fn use_ref_impl<T: 'static>(init: Thunk<'_, (), T>) -> Rc<T> {
    use_slot(|| init.call(()))
}

/// An immutable value that persists across renders.
#[inline]
pub fn use_ref<T: 'static, F: FnOnce() -> T>(init: F) -> Rc<T> {
    use_ref_impl(once!(init))
}

/// A [`NodeRef`] that persists across renders.
#[inline(never)]
pub fn use_node_ref() -> NodeRef {
    (*use_slot(NodeRef::default)).clone()
}

/// The handle returned by [`use_force_update`].
#[derive(Clone)]
pub struct UseForceUpdateHandle {
    comp: Weak<CompState>,
}

impl PartialEq for UseForceUpdateHandle {
    fn eq(&self, other: &Self) -> bool {
        self.comp.ptr_eq(&other.comp)
    }
}

impl UseForceUpdateHandle {
    /// Re-renders the component.
    pub fn force_update(&self) {
        schedule(&self.comp);
    }
}

/// A handle that re-renders the component on demand.
#[inline(never)]
pub fn use_force_update() -> UseForceUpdateHandle {
    let comp = use_slot(current_weak);
    UseForceUpdateHandle {
        comp: (*comp).clone(),
    }
}

type MemoSlot<T, D> = Rc<RefCell<Option<(D, Rc<T>)>>>;

/// The memo's slot, and its value if `deps` are unchanged.
#[inline(never)]
fn use_memo_impl<T: 'static, D: PartialEq + 'static>(deps: &D) -> (MemoSlot<T, D>, Option<Rc<T>>) {
    let slot = use_slot(|| RefCell::new(None::<(D, Rc<T>)>));
    let v = match &*slot.borrow() {
        Some((d, v)) if d == deps => Some(v.clone()),
        _ => None,
    };
    (slot, v)
}

/// Recomputes `f(&deps)` only when `deps` change.
#[inline]
pub fn use_memo<T: 'static, D: PartialEq + 'static, F: FnOnce(&D) -> T>(deps: D, f: F) -> Rc<T> {
    let (slot, v) = use_memo_impl::<T, D>(&deps);
    if let Some(v) = v {
        return v;
    }
    let v = Rc::new(f(&deps));
    *slot.borrow_mut() = Some((deps, v.clone()));
    v
}

/// A callback recreated only when `deps` change.
pub fn use_callback<IN: 'static, OUT: 'static, F, D>(deps: D, f: F) -> Callback<IN, OUT>
where
    F: Fn(IN, &D) -> OUT + 'static,
    D: PartialEq + 'static,
{
    let deps = Rc::new(deps);
    (*use_memo(deps, move |deps| {
        let deps = deps.clone();
        Callback::from(move |input| f(input, &deps))
    }))
    .clone()
}

// ---------------------------------------------------------------- effects

/// What an effect returns: something to run before the next effect or on
/// destruction.
pub trait TearDown: 'static {
    /// Runs the teardown.
    fn tear_down(self);
}

impl TearDown for () {
    fn tear_down(self) {}
}

impl<F: FnOnce() + 'static> TearDown for F {
    fn tear_down(self) {
        self()
    }
}

/// A boxed [`TearDown`], without a vtable.
struct TearBox {
    data: *mut (),
    run: unsafe fn(*mut ()),
}

unsafe fn run_teardown<T: TearDown>(p: *mut ()) {
    // SAFETY: made by `TearBox::new::<T>`.
    let t = unsafe { *Box::from_raw(p as *mut T) };
    t.tear_down();
}

impl TearBox {
    fn new<T: TearDown>(t: T) -> Self {
        Self {
            data: Box::into_raw(Box::new(t)) as *mut (),
            run: run_teardown::<T>,
        }
    }

    fn run(self) {
        // SAFETY: run once.
        unsafe { (self.run)(self.data) }
    }
}

/// A `use_effect*` hook.
#[derive(Default)]
struct EffectCell {
    /// The dependencies it last ran with.
    deps: RefCell<Option<Rc<dyn Any>>>,
    destructor: RefCell<Option<TearBox>>,
    /// As in yew: the latest render's effect, to run (once) after rendering.
    pending: RefCell<Option<Effect>>,
    registered: Cell<bool>,
    dead: Cell<bool>,
}

/// One `use_effect*` call.
struct Effect {
    deps: Rc<dyn Any>,
    /// Compares two of `deps`' type; `None` to run on every render.
    eq: Option<EqAny>,
    /// Runs it, given `deps`, returning its teardown.
    run: Box<dyn FnOnce(*const ()) -> Option<TearBox>>,
}

impl EffectCell {
    fn run_pending(&self) {
        let Some(effect) = self.pending.take() else {
            return;
        };
        if self.dead.get() {
            return;
        }
        let unchanged = match (&*self.deps.borrow(), effect.eq) {
            // SAFETY: `eq` is for `deps`' type, which `old`'s is.
            (Some(old), Some(eq)) => {
                (**old).type_id() == (*effect.deps).type_id()
                    && unsafe { eq(data(old), data(&effect.deps)) }
            }
            _ => false,
        };
        if !unchanged {
            if let Some(d) = self.destructor.take() {
                d.run();
            }
            let deps = effect.deps;
            *self.deps.borrow_mut() = Some(deps.clone());
            *self.destructor.borrow_mut() = (effect.run)(data(&deps));
        }
    }
}

impl Destroy for EffectCell {
    fn destroy(&self) {
        self.dead.set(true);
        self.pending.take();
        if let Some(d) = self.destructor.take() {
            d.run();
        }
    }
}

#[inline(never)]
fn use_effect_impl(effect: Effect) {
    let cell = use_slot(EffectCell::default);
    if !cell.registered.replace(true) {
        on_destroy(cell.clone());
    }
    // Run after rendering, unless already to run (with an earlier render's
    // effect, which this replaces).
    if cell.pending.replace(Some(effect)).is_none() {
        push_effect(Box::new(move || cell.run_pending()));
    }
}

#[inline(always)]
fn use_effect_base<D: 'static, T: TearDown, F: FnOnce(&D) -> T + 'static>(
    deps: D,
    eq: Option<EqAny>,
    f: F,
) {
    use_effect_impl(Effect {
        deps: Rc::new(deps),
        eq,
        run: Box::new(move |deps| {
            // SAFETY: run with the `deps` beside it.
            let t = f(unsafe { &*(deps as *const D) });
            // Avoid allocating for `()`.
            if TypeId::of::<T>() == TypeId::of::<()>() {
                None
            } else {
                Some(TearBox::new(t))
            }
        }),
    });
}

/// Runs `f` after rendering, whenever `deps` change.
#[inline]
pub fn use_effect_with<D: PartialEq + 'static, T: TearDown, F: FnOnce(&D) -> T + 'static>(
    deps: D,
    f: F,
) {
    use_effect_base(deps, Some(eq_any::<D>), f);
}

/// Runs `f` after every render.
#[inline]
pub fn use_effect<T: TearDown, F: FnOnce() -> T + 'static>(f: F) {
    use_effect_base((), None, move |_: &()| f());
}

// -------------------------------------------------------------- use_pending

/// The handle returned by [`use_pending`]: dereferences to the value to
/// show (as of the render it was returned by).
pub struct UsePendingHandle<T> {
    value: T,
    pending: bool,
    pick: UseStateSetter<Option<T>>,
}

impl<T: Clone> Clone for UsePendingHandle<T> {
    fn clone(&self) -> Self {
        Self {
            value: self.value.clone(),
            pending: self.pending,
            pick: self.pick.clone(),
        }
    }
}

impl<T> Deref for UsePendingHandle<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T: PartialEq> PartialEq for UsePendingHandle<T> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value && self.pending == other.pending && self.pick == other.pick
    }
}

impl<T: fmt::Debug> fmt::Debug for UsePendingHandle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.value.fmt(f)
    }
}

impl<T: PartialEq + 'static> UsePendingHandle<T> {
    /// The user's choice: shown (and re-rendered) while busy. Become busy in
    /// the same event (e.g. as saving starts), or it's forgotten.
    ///
    /// (It's forgotten when a render sees `busy` false: if `busy` becomes
    /// false and true again before rendering, e.g. as one save ends and
    /// another starts, it's still shown.)
    pub fn set(&self, value: T) {
        self.pick.set(Some(value));
    }

    /// Whether the value shown is the user's choice, not the saved value.
    pub fn is_pending(&self) -> bool {
        self.pending
    }
}

/// The value to show for `saved` (e.g. a value on a server) in a control
/// the user changes: while `busy` (saving a change, until `saved` is up to
/// date), the one the user last chose ([`UsePendingHandle::set`]);
/// otherwise `saved`. A control whose value is applied on every render (a
/// `<select>`'s `selected` options, an `<input>`'s `value`) then shows the
/// user's choice while it's saved, rather than the old value, and whatever
/// was saved after.
///
/// ```ignore
/// let saving = use_state(|| false);
/// let shown = use_pending(&saved_region, *saving);
/// let oninput = {
///     let (shown, saving) = (shown.clone(), saving.clone());
///     Callback::from(move |region| {
///         shown.set(region);
///         saving.set(true);
///         // When done (saved or not), and `saved_region` is up to date:
///         // `saving.set(false)`.
///         save(region);
///     })
/// };
/// // `selected={*shown == region}`
/// ```
///
/// (An extension: yew has no equivalent.)
pub fn use_pending<T: Clone + PartialEq + 'static>(saved: &T, busy: bool) -> UsePendingHandle<T> {
    let pick = use_state_eq(|| None::<T>);
    let pending = busy && pick.is_some();
    {
        // Forgotten when not busy (so as not to show when busy again, with
        // another change). (Setting it to `None` again does nothing.)
        let setter = pick.setter();
        use_effect_with((busy, pick.is_some()), move |&(busy, _)| {
            if !busy {
                setter.set(None);
            }
        });
    }
    UsePendingHandle {
        value: match &*pick {
            Some(pick) if busy => pick.clone(),
            _ => saved.clone(),
        },
        pending,
        pick: pick.setter(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component::{BaseComponent, HOOK_INDEX};
    use crate::{Html, ServerRenderer, use_context};

    /// Renders a component whose next render's hooks, `second`, find the
    /// slots of its first's.
    fn renders(first: fn(), second: fn()) -> bool {
        type Hooks = (fn(), fn());
        thread_local!(static HOOKS: Cell<Hooks> = const { Cell::new((|| (), || ())) });
        struct Component;
        impl BaseComponent for Component {
            type Properties = ();
            fn __run(_: &(), _: &Rc<CompState>) -> Option<Html> {
                let (first, second) = HOOKS.get();
                first();
                HOOK_INDEX.set(0);
                second();
                Some(Html::default())
            }
        }
        HOOKS.set((first, second));
        std::panic::catch_unwind(|| ServerRenderer::<Component>::with_props(()).render()).is_ok()
    }

    #[test]
    fn slots_are_of_one_type() {
        let int: fn() = || assert_eq!(*use_state(|| 1u32), 1);
        assert!(renders(int, int));
        // Another call, of the same type.
        assert!(renders(int, || assert_eq!(*use_state_eq(|| 2u32), 1)));
        assert!(!renders(int, || drop(use_state(|| 1i32))));
        assert!(!renders(int, || drop(use_state(String::new))));
        assert!(!renders(int, || drop(use_mut_ref(|| 1u32))));
        let context: fn() = || {
            let _ = use_context::<u32>();
        };
        assert!(renders(context, context));
        assert!(!renders(int, context));
    }
}
