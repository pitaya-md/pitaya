use pretty_assertions::assert_eq;

use super::*;

/// Runs `body` with `worker(source)`, which starts a worker, and `say(value)`, which shows a notice.
/// Copying large values takes longer than the short limits of other tests, so it has the app's.
fn with_worker(host: &Arc<MemoryHost>, body: &str) -> Arc<Plugin> {
    let mut spec = obsidian_spec(
        "test-plugin",
        &format!(
            "onload() {{
                const say = (value) => new obsidian.Notice(String(value));
                const worker = (source) =>
                    new Worker(URL.createObjectURL(new Blob([source], {{ type: 'text/javascript' }})));
                {body}
            }}"
        ),
    );
    spec.limits = Limits::default();
    let plugin = start(host, spec);
    plugin.load().wait_blocking().unwrap();
    plugin.enable().wait_blocking().unwrap();
    plugin
}

fn wait_for_notice(host: &MemoryHost, expected: &str) {
    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        for event in host.take_events() {
            match event {
                PluginEvent::NoticeShown { text, .. } if text == expected => return,
                PluginEvent::DomChanged(_) => {}
                event => seen.push(event),
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("{expected:?} never came, only {seen:#?}");
}

/// Compares values deeply, by structure and by class.
const SAME: &str = r"
    const same = (a, b, seen = new Map()) => {
        if (Object.is(a, b)) return true;
        if (typeof a !== 'object' || typeof b !== 'object' || !a || !b) return false;
        if (seen.has(a)) return seen.get(a) === b;
        seen.set(a, b);
        if (Object.prototype.toString.call(a) !== Object.prototype.toString.call(b)) return false;
        if (a.constructor.name !== b.constructor.name) return false;
        if (a instanceof Date) return Object.is(a.getTime(), b.getTime());
        if (a instanceof RegExp) return String(a) === String(b);
        if (a instanceof Map || a instanceof Set) return same([...a], [...b], seen);
        if (a instanceof ArrayBuffer) return same(new Uint8Array(a), new Uint8Array(b), seen);
        if (a instanceof Error) return a.message === b.message && same(a.cause, b.cause, seen);
        const keys = Object.keys(a);
        return a.length === b.length && keys.length === Object.keys(b).length
            && keys.every((key) => key in b && same(a[key], b[key], seen));
    };
";

const VALUES: &str = r"
    const values = () => {
        const bytes = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]);
        const cycle = { name: 'cycle' };
        cycle.self = cycle;
        const sparse = [1, , 3];
        sparse.extra = 'x';
        let deep = null;
        for (let depth = 0; depth < 50000; depth++) deep = { deep };
        return {
            text: 'a\ud800b \u{1f600}', numbers: [0, -0, 1.5, NaN, Infinity, -Infinity],
            big: 2n ** 80n, none: undefined, nil: null, date: new Date(5), invalid: new Date(NaN),
            pattern: /a+/gi, map: new Map([[{ key: 1 }, 'one'], ['two', new Set([1, undefined])]]),
            buffer: bytes.buffer, view: bytes.subarray(2, 5), same: bytes,
            floats: new Float32Array([1.5, -2]), data: new DataView(bytes.buffer, 1, 3),
            error: new RangeError('far', { cause: { code: 7 } }), cycle, sparse, deep,
            ['__proto__' + '']: 'own',
        };
    };
";

#[test]
fn a_worker_answers_with_what_it_was_sent() {
    let host = vault();
    let _plugin = with_worker(
        &host,
        &format!(
            "{SAME} {VALUES}
            const echo = worker(`onmessage = (event) => postMessage({{ got: event.data }})`);
            echo.onmessage = ({{ data }}) => {{
                const sent = values();
                const wrong = Object.keys(sent)
                    .filter((key) => key !== 'deep' && !same(sent[key], data.got[key]));
                say(wrong.length ? `changed: ${{wrong}}` : 'unchanged');
            }};
            echo.postMessage(values());"
        ),
    );
    wait_for_notice(&host, "unchanged");
}

#[test]
fn a_failing_worker_leaves_its_plugin_alone() {
    let host = vault();
    let mut spec = obsidian_spec(
        "test-plugin",
        "onload() {
            const start = (source, name) => {
                const worker = new Worker(URL.createObjectURL(new Blob([source])));
                worker.onerror = (event) => {
                    event.preventDefault();
                    new obsidian.Notice(`${name}: ${event.message}`);
                };
                return worker;
            };
            start('throw new TypeError(\"broken\")', 'throws');
            start('const =', 'syntax').onerror = (event) => {
                event.preventDefault();
                new obsidian.Notice(event.message.startsWith('SyntaxError') ? 'syntax' : event.message);
            };
            start('for (;;) {}', 'hangs');
            start('new Worker(\"blob:x\")', 'nested');
        }",
    );
    spec.limits = Limits {
        turn: Duration::from_millis(300),
        startup: Duration::from_millis(600),
        ..Limits::default()
    };
    let plugin = start(&host, spec);
    plugin.load().wait_blocking().unwrap();
    plugin.enable().wait_blocking().unwrap();
    let mut notices = Vec::new();
    let mut missing = Vec::new();
    wait_until("every failure", || {
        for event in host.take_events() {
            match event {
                PluginEvent::NoticeShown { text, .. } => notices.push(text),
                PluginEvent::MissingApi { name } => missing.push(name),
                PluginEvent::Failed(failure) => panic!("{failure}"),
                _ => {}
            }
        }
        notices.len() == 4
    });
    notices.sort_unstable();
    assert_eq!(
        notices,
        [
            "hangs: Error: The worker stopped: the plugin used the processor for more than 600ms \
             without a pause",
            "nested: ReferenceError: Property 'Worker' doesn't exist",
            "syntax",
            "throws: TypeError: broken",
        ]
    );
    assert_eq!(missing, ["window.Worker"]);
    assert_eq!(plugin.stop_reason(), None);
}

#[test]
fn workers_end_with_their_plugin() {
    let host = vault();
    let plugin = with_worker(
        &host,
        "const busy = `postMessage('started'); for (;;) {}`;
        const idle = `postMessage('started')`;
        let started = 0;
        const all = [busy, idle, idle].map((source) => {
            const one = worker(source);
            one.onmessage = () => { if (++started === 3) { all[2].terminate(); say('ready') } };
            return one;
        });",
    );
    wait_for_notice(&host, "ready");
    drop(plugin);
    wait_until("the end of the threads", || Arc::strong_count(&host) == 1);
}

#[test]
fn a_plugin_cannot_start_workers_without_limit() {
    let host = vault();
    let _plugin = with_worker(
        &host,
        "try {
            for (let index = 0; index < 20; index++) worker('');
        } catch (error) {
            say(error.message);
        }",
    );
    wait_for_notice(&host, "a plugin can have 8 workers at once");
}
