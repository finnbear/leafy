use leafy::prelude::*;
use leafy::virtual_dom::AttrValue;
use wasm_bindgen::UnwrapThrowExt;

use crate::history::EntryState;
#[cfg(feature = "hash")]
use crate::navigator::NavigatorKind;
use crate::prelude::*;
use crate::Routable;

/// What a [`Link`](struct@Link)'s query can be: whatever serde can serialize,
/// by the feature `query`; without it, only the default `()`.
pub trait LinkQuery: Clone + PartialEq {
    #[doc(hidden)]
    fn to_query_str(&self) -> Option<String>;
}

#[cfg(feature = "query")]
impl<T: Clone + PartialEq + serde::Serialize> LinkQuery for T {
    fn to_query_str(&self) -> Option<String> {
        serde_urlencoded::to_string(self).ok()
    }
}

#[cfg(not(feature = "query"))]
impl LinkQuery for () {
    fn to_query_str(&self) -> Option<String> {
        None
    }
}

/// What a [`Link`](struct@Link)'s state can be: anything, by the feature
/// `state`; without it, only the default `()`.
pub trait LinkState: Clone + PartialEq {
    #[doc(hidden)]
    fn into_entry(self) -> EntryState;
}

#[cfg(feature = "state")]
impl<T: Clone + PartialEq + 'static> LinkState for T {
    fn into_entry(self) -> EntryState {
        Some(std::rc::Rc::new(self))
    }
}

#[cfg(not(feature = "state"))]
impl LinkState for () {
    fn into_entry(self) -> EntryState {}
}

/// Props for [`Link`](struct@Link)
#[derive(Properties, Clone, PartialEq)]
pub struct LinkProps<R, Q = (), S = ()>
where
    R: Routable,
    Q: LinkQuery,
    S: LinkState,
{
    /// CSS classes to add to the anchor element (optional).
    #[prop_or_default]
    pub classes: Classes,
    /// Route that will be pushed when the anchor is clicked.
    pub to: R,
    /// Route query data
    #[prop_or_default]
    pub query: Option<Q>,
    /// Route state data
    #[prop_or_default]
    pub state: Option<S>,
    #[prop_or_default]
    pub disabled: bool,
    /// [`NodeRef`](leafy::html::NodeRef) for the `<a>` element.
    #[prop_or_default]
    pub anchor_ref: NodeRef,
    #[prop_or_default]
    pub children: Html,
}

/// A wrapper around `<a>` tag to be used with [`Router`](crate::Router)
#[component]
pub fn Link<R, Q = (), S = ()>(props: &LinkProps<R, Q, S>) -> Html
where
    R: Routable + 'static,
    Q: LinkQuery + 'static,
    S: LinkState + 'static,
{
    let LinkProps {
        classes,
        to,
        query,
        state,
        disabled,
        anchor_ref,
        children,
    } = props.clone();

    let navigator = use_navigator().expect_throw("failed to get navigator");

    let onclick = {
        let navigator = navigator.clone();
        let to = to.clone();
        let query = query.clone();
        let state = state.clone();

        Callback::from(move |e: MouseEvent| {
            if e.meta_key() || e.ctrl_key() || e.shift_key() || e.alt_key() {
                return;
            }
            e.prevent_default();
            let query = query.as_ref().map(|query| {
                query
                    .to_query_str()
                    .expect_throw("failed to serialize query")
            });
            let state = state.clone().map(S::into_entry).unwrap_or_default();
            navigator.push_entry(&to, query.as_deref(), state);
        })
    };

    let href = {
        let route_s = to.to_path();
        let pathname = navigator.prefix_basename(&route_s);
        #[cfg(feature = "query")]
        let composed = query
            .and_then(|query| query.to_query_str())
            .and_then(|query| crate::utils::compose_path(&pathname, &query));
        #[cfg(not(feature = "query"))]
        let composed = None;
        #[cfg_attr(not(feature = "hash"), allow(unused_mut))]
        let mut path = composed.unwrap_or_else(|| pathname.into_owned());

        #[cfg(feature = "hash")]
        if navigator.kind() == NavigatorKind::Hash {
            path.insert(0, '#');
        }

        AttrValue::from(path)
    };

    html! {
        <a class={classes}
            {href}
            {onclick}
            {disabled}
            ref={anchor_ref}
        >
            { children }
        </a>
    }
}
