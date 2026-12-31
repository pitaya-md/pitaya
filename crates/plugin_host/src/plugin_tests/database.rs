use std::{env, fs, path::PathBuf, process};

use super::*;

const HELPERS: &str = r"
    const done = (request) => new Promise((resolve, reject) => {
        request.onsuccess = () => resolve(request.result);
        request.onerror = (event) => { event.preventDefault?.(); reject(request.error); };
    });
    const complete = (transaction) => new Promise((resolve, reject) => {
        transaction.oncomplete = () => resolve();
        transaction.onabort = () => reject(transaction.error ?? new Error('aborted'));
    });
    const open = (name, version, upgrade = () => {}) => {
        const request = indexedDB.open(name, version);
        request.onupgradeneeded = (event) => upgrade(request.result, request.transaction, event);
        return done(request);
    };
    const walk = async (request, visit) => {
        for (;;) {
            const cursor = await done(request);
            if (!cursor) return;
            visit(cursor);
        }
    };
    const failure = async (run) => {
        try { await run(); } catch (error) { return error.name; }
        return 'nothing';
    };
    const equal = (actual, expected, what) => {
        const [left, right] = [JSON.stringify(actual), JSON.stringify(expected)];
        if (left !== right) throw new Error(`${what}: ${left} is not ${right}`);
    };
";

fn run(host: &Arc<MemoryHost>, body: &str) -> Arc<Plugin> {
    obsidian(host, &format!("async onload() {{ {HELPERS} {body} }}"))
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("pitaya-plugin-host-{}-{name}", process::id());
        let folder = env::temp_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn stores_ranges_indexes_and_cursors_work_as_in_a_browser() {
    run(
        &Arc::default(),
        r"
        const db = await open('books', 2, (db, transaction, event) => {
            equal([event.oldVersion, event.newVersion], [0, 2], 'versions');
            const books = db.createObjectStore('books', { keyPath: 'id', autoIncrement: true });
            books.add({ title: 'Emma', year: 1815, tags: ['novel', 'classic', 'novel'] });
            books.createIndex('year', 'year');
            books.createIndex('title', 'title', { unique: true });
            books.createIndex('tags', 'tags', { multiEntry: true });
            db.createObjectStore('plain');
        });
        equal([db.name, db.version, [...db.objectStoreNames]], ['books', 2, ['books', 'plain']], 'database');
        const write = db.transaction(['books'], 'readwrite');
        const books = write.objectStore('books');
        const value = { title: 'Dune', year: 1965, tags: ['novel'] };
        const added = books.add(value);
        value.title = 'changed later';
        equal(await done(added), 2, 'generated key');
        equal(await done(books.put({ id: 10, title: 'Ulysses', year: 1922, tags: [] })), 10, 'own key');
        equal(await done(books.add({ title: 'Persuasion', year: 1815 })), 11, 'next key');
        await complete(write);

        const read = () => db.transaction('books').objectStore('books');
        equal((await done(read().get(2))).title, 'Dune', 'the value at the call is stored');
        equal(await done(read().getAllKeys(IDBKeyRange.bound(1, 10, true, true))), [2], 'open range');
        equal(await done(read().getAllKeys(IDBKeyRange.lowerBound(2))), [2, 10, 11], 'lower bound');
        equal(await done(read().getAllKeys(IDBKeyRange.upperBound(2), 1)), [1], 'limit');
        equal(await done(read().count(IDBKeyRange.upperBound(10, true))), 2, 'count');
        equal(await done(read().get(99)) === undefined, true, 'nothing there');
        const index = (name) => read().index(name);
        equal(await done(index('year').getAllKeys(1815)), [1, 11], 'an index with two entries');
        equal((await done(index('title').get('Emma'))).id, 1, 'an index that existed values went into');
        equal(await done(index('tags').getAllKeys('novel')), [1, 2], 'one entry for each tag');
        equal(await done(index('tags').count()), 3, 'each value once');

        const seen = [];
        for (const direction of ['next', 'nextunique', 'prev', 'prevunique']) {
            const visited = [];
            await walk(index('year').openCursor(null, direction), (cursor) => {
                visited.push([cursor.key, cursor.primaryKey, cursor.value.title.slice(0, 1)]);
                cursor.continue();
            });
            seen.push(visited);
        }
        equal(seen, [
            [[1815, 1, 'E'], [1815, 11, 'P'], [1922, 10, 'U'], [1965, 2, 'D']],
            [[1815, 1, 'E'], [1922, 10, 'U'], [1965, 2, 'D']],
            [[1965, 2, 'D'], [1922, 10, 'U'], [1815, 11, 'P'], [1815, 1, 'E']],
            [[1965, 2, 'D'], [1922, 10, 'U'], [1815, 1, 'E']],
        ], 'cursors');
        const skipped = [];
        await walk(read().openKeyCursor(), (cursor) => {
            skipped.push(cursor.key);
            if (cursor.key === 1) cursor.continue(5); else cursor.advance(1);
        });
        equal(skipped, [1, 10, 11], 'a cursor that skips');

        const edit = db.transaction('books', 'readwrite');
        await walk(edit.objectStore('books').openCursor(), (cursor) => {
            if (cursor.key === 2) cursor.delete();
            else { cursor.value.year += 1; cursor.update(cursor.value); }
            cursor.continue();
        });
        await complete(edit);
        equal(await done(index('year').getAllKeys()), [1, 11, 10], 'indexes follow a cursor');
        equal(await done(index('title').getKey('Dune')) === undefined, true, 'a deleted value leaves its indexes');

        const mistakes = db.transaction('books', 'readwrite').objectStore('books');
        equal(await failure(() => done(mistakes.add({ id: 1, title: 'x' }))), 'ConstraintError', 'same key');
        equal(await failure(() => done(mistakes.put({ id: 3, title: 'Emma' }))), 'ConstraintError', 'unique index');
        equal(await done(mistakes.put({ id: 1, title: 'Emma', year: 1 })), 1, 'itself is no conflict');
        equal(await failure(() => mistakes.put({ title: 'x' }, 5)), 'DataError', 'two keys');
        equal(await failure(() => mistakes.put({ title: () => {} })), 'DataCloneError', 'a function');
        equal(await failure(() => read().put({})), 'ReadOnlyError', 'a reading transaction');
        equal(await failure(() => db.transaction('none')), 'NotFoundError', 'no such store');
        equal(await failure(() => db.createObjectStore('late')), 'InvalidStateError', 'no upgrade');
        ",
    );
}

#[test]
fn transactions_undo_everything_or_nothing() {
    run(
        &Arc::default(),
        r"
        const db = await open('bank', 1, (db) => db.createObjectStore('money'));
        const start = (mode = 'readwrite') => db.transaction('money', mode);
        const value = async (key) => done(start('readonly').objectStore('money').get(key));
        await done(start().objectStore('money').put(1, 'a'));

        const aborted = start();
        aborted.objectStore('money').put(2, 'a');
        await done(aborted.objectStore('money').put(2, 'b'));
        aborted.abort();
        equal(await failure(() => complete(aborted)), 'Error', 'abort');
        equal([await value('a'), await value('b') ?? null], [1, null], 'after an abort');
        equal(await failure(() => aborted.objectStore('money').get('a')), 'InvalidStateError', 'over');

        const conflicting = start();
        conflicting.objectStore('money').put(3, 'a');
        conflicting.objectStore('money').add(4, 'a');
        equal(await failure(() => complete(conflicting)), 'ConstraintError', 'an error nobody handles');
        equal(await value('a'), 1, 'after an error');

        const order = [];
        const first = start(), second = start('readonly'), third = start();
        first.objectStore('money').put(5, 'a');
        second.objectStore('money').get('a').onsuccess = (event) => order.push(event.target.result);
        third.objectStore('money').put(6, 'a');
        first.oncomplete = () => order.push('first');
        third.oncomplete = () => order.push('third');
        await Promise.all([complete(second), new Promise((resolve) => third.addEventListener('complete', resolve))]);
        equal(order.includes(5), true, `a reader sees what was asked for before it: ${order}`);
        equal(order.indexOf('first') < order.indexOf('third'), true, 'writers in order');

        const kept = start();
        const store = kept.objectStore('money');
        for (let round = 0; round < 20; round++) store.put((await done(store.get('a'))) + 1, 'a');
        await complete(kept);
        equal(await value('a'), 26, 'promises keep a transaction alive');
        const over = start();
        await complete(over);
        equal(await failure(() => over.objectStore('money').get('a')), 'InvalidStateError', 'an empty one ends');

        db.onversionchange = () => db.close();
        const failed = await failure(() => open('bank', 2, (db) => {
            db.createObjectStore('new');
            throw new Error('stop');
        }));
        equal(failed, 'AbortError', 'a failed upgrade');
        const again = await open('bank');
        equal([again.version, [...again.objectStoreNames]], [1, ['money']], 'an upgrade is undone');
        equal(await failure(() => open('bank', 0.5)), 'TypeError', 'version');
        again.close();
        equal((await indexedDB.databases()).length, 1, 'databases');
        await done(indexedDB.deleteDatabase('bank'));
        equal((await indexedDB.databases()).length, 0, 'deleted');
        const fresh = await open('bank', 1, (db) => db.createObjectStore('money'));
        equal(await done(fresh.transaction('money').objectStore('money').count()), 0, 'nothing is left');
        ",
    );
}

#[test]
fn databases_outlive_the_plugin_and_belong_to_it_alone() {
    let folder = Folder::new("databases");
    let host = || Arc::new(MemoryHost::default().with_database_folder(folder.0.clone()));
    let first = run(
        &host(),
        "const db = await open('notes', 3, (db) => db.createObjectStore('s', { autoIncrement: true }));
         const transaction = db.transaction('s', 'readwrite');
         transaction.objectStore('s').add({ when: new Date(5), bytes: new Uint8Array([1, 2]) });
         await complete(transaction);",
    );
    drop(first);
    run(
        &host(),
        "const db = await open('notes');
         equal(db.version, 3, 'version');
         const store = db.transaction('s', 'readwrite').objectStore('s');
         const [value] = await done(store.getAll());
         equal([value.when.getTime(), [...value.bytes]], [5, [1, 2]], 'value');
         equal(await done(store.add('next')), 2, 'the generator goes on');",
    );
    let other = start(
        &host(),
        obsidian_spec(
            "other-plugin",
            "async onload() {
                const found = await indexedDB.databases();
                if (found.length) throw new Error('it sees the databases of another plugin');
            }",
        ),
    );
    other.load().wait_blocking().unwrap();
    other.enable().wait_blocking().unwrap();
}

#[test]
fn a_plugin_starts_again_while_its_old_thread_is_stuck() {
    let folder = Folder::new("stuck");
    let host = Arc::new(MemoryHost::default().with_database_folder(folder.0.clone()));
    let stuck = run(
        &host,
        "const db = await open('notes', 1, (db) => db.createObjectStore('s'));
         const transaction = db.transaction('s', 'readwrite');
         transaction.objectStore('s').put('kept', 1);
         await complete(transaction);
         setTimeout(() => /(a+)+!/.test('a'.repeat(60)), 0);",
    );
    wait_until("the timeout", || stuck.stop_reason().is_some());

    let started = Instant::now();
    run(
        &host,
        "const db = await open('notes');
         equal(await done(db.transaction('s').objectStore('s').get(1)), 'kept', 'value');",
    );
    assert!(started.elapsed() < Duration::from_secs(3));
}
