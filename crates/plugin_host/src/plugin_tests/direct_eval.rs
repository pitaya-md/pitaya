use super::*;

#[test]
fn a_script_runs_with_the_this_of_its_place() {
    let plugin = obsidian(
        &vault(),
        r#"onload() {
            const run = (script, self) => function () { return eval(script) }.call(self);
            const other = { eval(value) { return value + 1 } };
            const self = { name: 'me', add(a, b) { return a + b } };
            const cases = [
                ['this.name', 'me'],
                ['const it = this; it.add(1, 2);', 3],
                ["const it = this\nit.add(\n  1,\n  2\n)\n", 3],
                ['let x = 1 // note; x\nx = x\n+ 1\nx', 2],
                ["const f = () => { return 'a;b' }; f() + `;${this.name}`", 'a;b;me'],
                ['double(4); function double(a) { return a * 2 }', undefined],
                ['if (this.name) { this.seen = true }', undefined],
                ['(() => this.name)()', 'me'],
            ];
            for (const [script, expected] of cases) {
                const value = run(script, self);
                if (value !== expected) throw new Error(`${script} gave ${value}`);
            }
            if (!self.seen || other.eval(1) !== 2) throw new Error('not run');
            let failed;
            try { run('this is wrong', self) } catch (error) { failed = error }
            if (!(failed instanceof SyntaxError)) throw new Error('no syntax error');
        }"#,
    );
    plugin.disable().wait_blocking().unwrap();
}
