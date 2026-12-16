//! A template's copy that doesn't match its walk (as if something changed
//! it, or the cached template it's copied from): simulated by making
//! `importNode` drop a node.

// (The tests that panic aren't in the suite.)
#![allow(dead_code)]

use super::*;

/// Makes the next `n` copies of a template with an `<i class="{class}">`
/// lack it; if `source`, by removing it from the template copied (the
/// cached one), so that every copy after lacks it too.
fn corrupt_next(class: &str, n: u32, source: bool) {
    js_sys::Function::new_no_args(&format!(
        "window.__corrupt = {{ sel: 'i.{class}', n: {n}, source: {source} }};
        if (!window.__importNode) {{
            window.__importNode = Document.prototype.importNode;
            Document.prototype.importNode = function(node, deep) {{
                const c = window.__corrupt;
                const find = (n) => n.querySelector && n.querySelector(c.sel);
                if (c.n > 0 && c.source && find(node)) {{
                    c.n--;
                    find(node).remove();
                }}
                const copy = window.__importNode.call(this, node, deep);
                if (c.n > 0 && !c.source && find(copy)) {{
                    c.n--;
                    find(copy).remove();
                }}
                return copy;
            }};
        }}"
    ))
    .call0(&wasm_bindgen::JsValue::NULL)
    .unwrap();
}

/// (A component of its own for each test: each its own template, so cached
/// apart.)
macro_rules! walked {
    ($name:ident, $f:ident, $class:literal) => {
        #[function_component($name)]
        fn $f() -> Html {
            let n = use_state(|| 0u32);
            let onclick = {
                let n = n.clone();
                Callback::from(move |_: MouseEvent| n.set(*n + 1))
            };
            // (The `<i>` last: missing, its holes have nowhere to go, rather
            // than on whatever took its place.)
            html! {
                <div>
                    <b>{"b"}</b>
                    <i class={$class} title={n.to_string()} {onclick}>{*n}</i>
                </div>
            }
        }
    };
}

/// Mounts `C`, checking it renders (and re-renders) as it should.
async fn mount_walked<C: BaseComponent<Properties = ()>>(class: &str) -> TestResult {
    let el = mount::<C>(());
    tick().await;
    eq!(
        html(&el),
        format!(r#"<div><b>b</b><i class="{class}" title="0">0</i></div>"#)
    );
    click(&el, "i");
    tick().await;
    eq!(
        html(&el),
        format!(r#"<div><b>b</b><i class="{class}" title="1">1</i></div>"#)
    );
    Ok(())
}

walked!(WalkedCopy, walked_copy, "copy");
walked!(WalkedCache, walked_cache, "cache");
walked!(WalkedPanics, walked_panics, "panics");

/// A copy missing a node: the walk tries a fresh one.
pub async fn test_walk_bad_copy() -> TestResult {
    corrupt_next("copy", 1, false);
    mount_walked::<WalkedCopy>("copy").await?;
    // And again, from the cache.
    mount_walked::<WalkedCopy>("copy").await
}

/// The cached template missing a node (so every copy of it): the walk
/// parses it anew, and caches that.
pub async fn test_walk_bad_cache() -> TestResult {
    // (Cached first.)
    mount_walked::<WalkedCache>("cache").await?;
    corrupt_next("cache", 1, true);
    mount_walked::<WalkedCache>("cache").await?;
    mount_walked::<WalkedCache>("cache").await
}

/// Panics, with the details of the failed walk (see the console): every
/// copy missing a node. (Not in the suite, which a panic ends: run it on
/// its own, as the suite's first test.)
pub async fn test_walk_panics() -> TestResult {
    corrupt_next("panics", 100, false);
    mount::<WalkedPanics>(());
    tick().await;
    Err("didn't panic".into())
}

/// Makes the next `n` insertions of an `<s class="thief">` remove the node
/// after the one it's inserted before: something changing a template's copy
/// while it's walked (as its holes are mounted).
fn thieve_next(n: u32) {
    js_sys::Function::new_no_args(&format!(
        "window.__thief = {n};
        if (!window.__insertBefore) {{
            window.__insertBefore = Node.prototype.insertBefore;
            Node.prototype.insertBefore = function(node, before) {{
                const first = node.nodeType === 11 ? node.firstChild : node;
                const thief = first && first.classList && first.classList.contains('thief');
                const r = window.__insertBefore.call(this, node, before);
                if (thief && window.__thief > 0 && before && before.nextSibling) {{
                    window.__thief--;
                    before.nextSibling.remove();
                }}
                return r;
            }};
        }}"
    ))
    .call0(&wasm_bindgen::JsValue::NULL)
    .unwrap();
}

#[function_component(Mutated)]
fn mutated() -> Html {
    // The hole's content goes before the `<i>`; the walk then needs the `<u>`
    // (for its title, which isn't a literal, so isn't in the template).
    html! {
        <div>{html! { <s class="thief"></s> }}<i></i><u title={String::from("u")}></u></div>
    }
}

/// Mounts `Mutated`, the `<s>` removing the `<u>` (once, or every time).
async fn mount_mutated() -> TestResult {
    let el = mount::<Mutated>(());
    tick().await;
    eq!(
        html(&el),
        r#"<div><s class="thief"></s><i></i><u title="u"></u></div>"#
    );
    Ok(())
}

/// A copy changed while it's walked, once: the walk tries a fresh one.
pub async fn test_walk_mutated_once() -> TestResult {
    thieve_next(1);
    mount_mutated().await
}

/// A copy changed while it's walked, every time: panics (see the console).
/// (Run on its own, as `test_walk_panics`.)
pub async fn test_walk_mutated_always() -> TestResult {
    thieve_next(100);
    mount_mutated().await?;
    Err("didn't panic".into())
}
