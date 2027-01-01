//! Provides routing faculties using the browser history API to build
//! Single Page Applications (SPAs) using [Yew web framework](https://yew.rs).
//!
//! # Usage
//!
//! ```rust
//! use leafy::functional::*;
//! use leafy::prelude::*;
//! use leafy_router::prelude::*;
//!
//! #[derive(Debug, Clone, Copy, PartialEq, Routable)]
//! enum Route {
//!     #[at("/")]
//!     Home,
//!     #[at("/secure")]
//!     Secure,
//!     #[not_found]
//!     #[at("/404")]
//!     NotFound,
//! }
//!
//! #[component(Secure)]
//! fn secure() -> Html {
//!     let navigator = use_navigator().unwrap();
//!
//!     let onclick_callback = Callback::from(move |_| navigator.push(&Route::Home));
//!     html! {
//!         <div>
//!             <h1>{ "Secure" }</h1>
//!             <button onclick={onclick_callback}>{ "Go Home" }</button>
//!         </div>
//!     }
//! }
//!
//! #[component(Main)]
//! fn app() -> Html {
//!     html! {
//!         <BrowserRouter>
//!             <Switch<Route> render={switch} />
//!         </BrowserRouter>
//!     }
//! }
//!
//! fn switch(routes: Route) -> Html {
//!     match routes {
//!         Route::Home => html! { <h1>{ "Home" }</h1> },
//!         Route::Secure => html! {
//!             <Secure />
//!         },
//!         Route::NotFound => html! { <h1>{ "404" }</h1> },
//!     }
//! }
//! ```
//!
//! # Internals
//!
//! The router registers itself as a context provider and makes location information and navigator
//! available via [`hooks`].
//!
//! # State
//!
//! The [`Location`](crate::history::Location) API has a way to access / store state associated with
//! session history: its `state()`.
//!
//! # Features
//!
//! All on by default, for what yew-router has; without them, a smaller wasm.
//!
//! - `hash`: [`HashRouter`] and `HashHistory`.
//! - `query`: queries from and to Rust types, as [`query`] does them.
//! - `state`: a state with a history's entry.

extern crate self as leafy_router;

#[doc(hidden)]
#[path = "macro_helpers.rs"]
pub mod __macro;
pub mod components;
pub mod hooks;
pub mod navigator;
mod routable;
pub mod router;

pub mod switch;
pub mod utils;

pub use routable::{AnyRoute, Routable};
#[cfg(feature = "hash")]
pub use router::HashRouter;
pub use router::{BrowserRouter, Router};
pub use switch::Switch;

pub mod history;
#[cfg(feature = "query")]
pub mod query;

pub mod prelude {
    //! Prelude module to be imported when working with `yew-router`.
    //!
    //! This module re-exports the frequently used types from the crate.

    pub use crate::components::{Link, Redirect};
    pub use crate::history::Location;
    pub use crate::hooks::*;
    pub use crate::navigator::Navigator;
    #[cfg(feature = "query")]
    pub use crate::navigator::{NavigationError, NavigationResult};

    #[cfg(feature = "hash")]
    pub use crate::HashRouter;
    #[doc(no_inline)]
    pub use crate::Routable;
    pub use crate::{BrowserRouter, Router, Switch};
}
