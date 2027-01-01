//! Histories' API, as yew-router's, by the one that needs no browser.

use leafy_router::history::{AnyHistory, History, MemoryHistory};
use std::cell::Cell;
use std::rc::Rc;

#[test]
fn goes_back_and_forward() {
    let history = AnyHistory::from(MemoryHistory::with_entries(["/a", "/b?q=1#h"]));
    assert_eq!(history.len(), 2);
    let location = history.location();
    assert_eq!(
        (location.path(), location.query_str(), location.hash()),
        ("/b", "?q=1", "#h")
    );
    let heard = Rc::new(Cell::new(0));
    let listener = history.listen({
        let heard = Rc::clone(&heard);
        move || heard.set(heard.get() + 1)
    });
    history.back();
    assert_eq!(history.location().path(), "/a");
    history.go(-5);
    assert_eq!(history.location().path(), "/a");
    history.forward();
    assert_eq!(history.location(), location);
    history.back();
    history.push(String::from("/c"));
    assert_eq!((history.len(), heard.get()), (2, 5));
    drop(listener);
    history.replace("/d");
    assert_eq!((history.len(), heard.get()), (2, 5));
    assert_eq!(history.location().path(), "/d");
}

#[cfg(feature = "state")]
#[test]
fn states_stay_with_their_entries() {
    let history = MemoryHistory::new();
    history.push_with_state("/a", 7u8);
    history.push("/a");
    assert_eq!(history.location().state::<u8>(), None);
    let id = history.location().id();
    history.back();
    assert_eq!(history.location().state::<u8>().as_deref(), Some(&7));
    assert_eq!(history.location().state::<u16>(), None);
    assert_ne!(history.location().id(), id);
    history.replace_with_state("/b", "text");
    assert_eq!(history.location().state::<&str>().as_deref(), Some(&"text"));
}

#[cfg(feature = "query")]
#[test]
fn queries() {
    use leafy_router::query::Raw;
    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct Page {
        name: String,
        n: u32,
    }
    let page = || Page {
        name: "a b&#é".into(),
        n: 3,
    };
    let history = MemoryHistory::new();
    history.push_with_query("/list", page()).unwrap();
    assert_eq!(history.location().query_str(), "?name=a+b%26%23%C3%A9&n=3");
    assert_eq!(history.location().query::<Page>().unwrap(), page());
    for (query, kept) in [("x#y", "?x%23y"), ("?x", "?x"), ("", "")] {
        history.replace_with_query("/r?old#h", Raw(query)).unwrap();
        let location = history.location();
        assert_eq!((location.query_str(), location.hash()), (kept, "#h"));
    }
    assert!(history.location().query::<Page>().is_err());
    #[cfg(feature = "state")]
    {
        history
            .push_with_query_and_state("/s", page(), 1u8)
            .unwrap();
        assert!(history.location().state::<u8>().is_some());
        assert_eq!(history.location().query::<Page>().unwrap(), page());
    }
}
