use pretty_assertions::assert_eq;
use serde_json::json;

use super::{
    application::{missing, observe},
    *,
};

/// ```wat
/// (module
///   (import "env" "seen" (func $seen (param i32)))
///   (memory (export "memory") 1)
///   (table 1 funcref)
///   (elem (i32.const 0) $multiply)
///   (func $multiply (export "multiply") (param i64 i64) (result i64)
///     (i64.mul (local.get 0) (local.get 1)))
///   (func (export "grow") (result i32)
///     (drop (memory.grow (i32.const 1)))
///     (i32.store (i32.const 65536) (i32.const 42))
///     (call $seen (i32.load (i32.const 65536)))
///     (memory.size))
///   (func (export "indirect") (param i64 i64) (result i64)
///     (call_indirect (param i64 i64) (result i64)
///       (local.get 0) (local.get 1) (i32.const 0)))
///   (func (export "divide") (result i32)
///     (i32.div_s (i32.const 1) (i32.const 0))))
/// ```
const MODULE: &str = "AGFzbQEAAAABDwNgAn5+AX5gAAF/YAF/AAIMAQNlbnYEc2VlbgACAwUEAAEAAQQEAXAAAQUDAQABBzAFCG11bHRp\
    cGx5AAEEZ3JvdwACCGluZGlyZWN0AAMGZGl2aWRlAAQGbWVtb3J5AgAJBwEAQQALAQEKOQQHACAAIAF+CxsAQQFA\
    ABpBgIAEQSo2AgBBgIAEKAIAEAA/AAsLACAAIAFBABEAAAsHAEEBQQBtCw==";

#[test]
fn web_assembly_runs_with_its_memory_imports_and_traps() {
    let host = vault();
    let seen = observe(
        &host,
        &format!(
            "const bytes = Uint8Array.from(atob('{MODULE}'), (one) => one.charCodeAt(0));
             const header = [0, 97, 115, 109, 1, 0, 0, 0, 1, 4, 1, 96, 0, 0, 3, 2, 1, 0];
             const vectors = [10, 9, 1, 7, 0, 65, 0, 253, 15, 26, 11];
             seen.valid = [bytes, bytes.slice(0, 40), Uint8Array.of(...header, ...vectors)]
                 .map((module) => WebAssembly.validate(module));
             const env = {{ seen: (value) => (seen.imported = value) }};
             const {{ instance }} = await WebAssembly.instantiate(bytes, {{ env }});
             const {{ multiply, grow, indirect, divide, memory }} = instance.exports;
             seen.product = String(multiply(-3_000_000_019n, 7_000_000_001n));
             seen.indirect = String(indirect(1n << 62n, 6n));
             seen.pages = grow();
             seen.memory = [memory.buffer.byteLength, new Uint8Array(memory.buffer)[65536]];
             try {{ divide(); }} catch (error) {{
                 seen.trap = error instanceof WebAssembly.RuntimeError;
             }}"
        ),
    );
    assert_eq!(
        seen,
        json!({
            "valid": [true, false, false],
            "imported": 42,
            "product": "-2553256062290448403",
            "indirect": "-9223372036854775808",
            "pages": 2,
            "memory": [131_072, 42],
            "trap": true,
        })
    );
}

#[test]
fn a_script_element_runs_its_text_or_a_blob_once() {
    let host = vault();
    let seen = observe(
        &host,
        "seen.order = [];
         window.say = (text) => seen.order.push(text);
         const failed = [];
         window.addEventListener('error', (event) => failed.push([event.message, event.filename]));
         const run = (source) => new Promise((resolve) => {
             const script = document.createElement('script');
             script.src = source;
             script.onload = () => resolve('load');
             script.onerror = () => resolve('error');
             document.head.append(script);
         });
         const blob = (text) => URL.createObjectURL(new Blob([text]));

         const inline = document.createElement('script');
         inline.textContent = 'say(`inline`)';
         document.head.append(inline);
         say('after inline');
         document.body.append(inline);
         const markup = document.createElement('div');
         markup.innerHTML = '<script>say(`markup`)</script>';
         document.body.append(markup);

         seen.good = await run(blob('var shared = 1; say(`blob`)'));
         seen.shared = window.shared;
         const bad = blob('throw new Error(`broken`)');
         seen.bad = [await run(bad), failed.length, failed[0][0], failed[0][1] === bad];
         seen.remote = await run('https://example.com/script.js');",
    );
    assert_eq!(
        seen,
        json!({
            "order": ["inline", "after inline", "blob"],
            "good": "load",
            "shared": 1,
            "bad": ["load", 1, "Error: broken", true],
            "remote": "error",
        })
    );
    assert!(!missing(&host).is_empty());
}

#[test]
fn memory_of_web_assembly_counts_in_the_limit_of_the_plugin() {
    let seen = observe(
        &vault(),
        "const memory = new WebAssembly.Memory({ initial: 1 });
         try { memory.grow(16_000); } catch (error) { seen.grown = error.name; }
         seen.kept = memory.buffer.byteLength;",
    );
    assert_eq!(seen, json!({ "grown": "RangeError", "kept": 65536 }));
}
