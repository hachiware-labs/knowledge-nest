import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { test } from 'node:test';
import { Client } from '@modelcontextprotocol/client';
import { StdioClientTransport } from '@modelcontextprotocol/client/stdio';

const root = resolve(import.meta.dirname, '..');

async function project(t) {
  const cwd = await mkdtemp(join(tmpdir(), 'nest-optimize-'));
  t.after(() => rm(cwd, { recursive: true, force: true }));
  const run = (...args) => {
    const result = spawnSync(process.execPath, [join(root, 'tools/rag/cli.mjs'), ...args, '--json'], {
      cwd, encoding: 'utf8',
    });
    assert.equal(result.status, 0, result.stderr + result.stdout);
    return JSON.parse(result.stdout).data;
  };
  return { cwd, run };
}

test('optimize reuses the saved source and keeps the active build', async (t) => {
  const { cwd, run } = await project(t);
  run('init', 'rag', '.', '--no-llm', '--no-embedding');
  const config = await readFile(join(root, 'benches/retrieval/keyword.yaml'), 'utf8');
  await writeFile(join(cwd, 'KnowledgeNestfile.yaml'), config);
  await mkdir(join(cwd, 'docs'), { recursive: true });
  const source = join(cwd, 'docs/a.txt');
  await writeFile(source, 'retrieval engine '.repeat(80));
  const base = run('build');
  await writeFile(join(cwd, 'cases.jsonl'), JSON.stringify({
    question: 'retrieval', evidence: [{ doc: 'docs:a.txt' }], split: 'dev',
  }));
  run('eval-data', 'import', 'cases.jsonl');
  await writeFile(source, 'unrelated text');
  await writeFile(join(cwd, 'tune.yaml'), `optimize:
  base: KnowledgeNestfile.yaml
  vary:
    - name: layout
      options:
        shorter:
          transform:
            - text.normalize: { unicode: nfkc }
            - chunk.length: { unit: characters, size: 400, overlap: 50 }
        code:
          index:
            - index.keyword: { tokenizer: code }
        search:
          search:
            - query.normalize: { unicode: nfkc }
            - retrieval.keyword: { top_k: 20 }
            - context.assemble: { budget_chars: 4000 }
  goal:
    main: eval.ndcg@10
`);
  const info = run('optimize', 'inspect');
  assert.equal(info.project.build_id, base.build_id);
  assert.equal(info.evaluation.dev_cases, 1);
  assert.ok(info.evaluation.metrics.includes('ndcg@10'));
  assert.ok(info.available_modules.some(m => m.name === 'rerank.proximity' && m.args.window.min === 2));
  assert.ok(!JSON.stringify(info).includes('127.0.0.1'));
  assert.ok(!Object.hasOwn(info.evaluation, 'cases'));
  assert.ok(!Object.hasOwn(info.current, 'source'));
  const plan = run('optimize', 'plan', 'tune.yaml');
  assert.equal(plan.max_rebuilds, 2);
  assert.deepEqual(plan.trials.map(t => t.rebuild_from), [null, 'transform', 'index', null]);
  assert.equal(run('optimize', 'validate', 'tune.yaml').valid, true);
  await assert.rejects(readFile(join(cwd, '.knowledge-nest/trials/tune/results.json')), { code: 'ENOENT' });
  const instruction = await readFile(join(cwd, 'tune.yaml'), 'utf8');
  for (const [before, after] of [['top_k: 20', 'top_k: 101'], ['top_k: 20', 'top_k: 5'], ['eval.ndcg@10', 'eval.unknown@10']]) {
    await writeFile(join(cwd, 'invalid.yaml'), instruction.replace(before, after));
    const result = spawnSync(process.execPath, [join(root, 'tools/rag/cli.mjs'), 'optimize', 'validate', 'invalid.yaml', '--json'], { cwd, encoding: 'utf8' });
    assert.notEqual(result.status, 0);
    assert.equal(JSON.parse(result.stdout).status, 'failed');
  }
  const { trials, best_trial } = run('optimize', 'tune.yaml');
  assert.deepEqual(plan.trials.map(t => t.name), trials.map(t => t.name));
  assert.equal(best_trial, 0);
  assert.equal(trials.length, 4);
  for (const trial of trials) {
    assert.equal(trial.state, 'evaluated', JSON.stringify(trial));
    assert.equal(trial.values['eval.ndcg@10'], 1);
  }
  assert.equal(trials[0].builds.eval, base.build_id);
  assert.notEqual(trials[1].builds.eval, base.build_id);
  assert.notEqual(trials[2].builds.eval, base.build_id);
  assert.equal(trials[3].builds.eval, base.build_id);
  assert.equal(run('eval').build_id, base.build_id);
  const lengths = run('optimize', join(root, 'benches/retrieval/optimize-length.yaml'));
  assert.equal(lengths.trials.length, 3);
  for (const trial of lengths.trials) assert.equal(trial.values['eval.mrr@10'], 1);
  const expanded = run('optimize', join(root, 'benches/retrieval/optimize-multi-query.yaml'));
  assert.equal(expanded.trials.length, 8);
  for (const trial of expanded.trials) {
    assert.equal(trial.values['eval.ndcg@10'], 1, JSON.stringify(trial));
    assert.equal(trial.builds.eval, base.build_id);
  }
  const proximity = run('optimize', join(root, 'benches/retrieval/optimize-document-proximity.yaml'));
  assert.equal(proximity.trials.length, 10);
  for (const trial of proximity.trials) {
    assert.equal(trial.values['eval.ndcg@10'], 1, JSON.stringify(trial));
    assert.equal(trial.builds.eval, base.build_id);
  }
  const multi = run('search', 'retrieval engine', '--config', join(root, 'benches/retrieval/multi-query.yaml'));
  assert.equal(multi.results.length, 1);
  assert.equal(multi.results[0].evidence.source.objectId, 'a.txt');
});

test('code trials compare identifier splitting against quoted evidence', async (t) => {
  const { cwd, run } = await project(t);
  const docs = join(cwd, 'docs');
  await mkdir(docs);
  const quote = 'fn calculateInvoiceTotal() -> u32 { 42 }';
  await writeFile(join(docs, 'billing.rs'), quote);
  run('init', 'mcp', '.', '--source', docs, '--no-embedding', '--no-ocr', '--code');
  // Start with unsplit identifiers, so a successful trial must beat the base.
  const path = join(cwd, 'KnowledgeNestfile.yaml');
  await writeFile(path, (await readFile(path, 'utf8')).replace('tokenizer: code', 'tokenizer: lindera'));
  run('build');
  await writeFile(join(cwd, 'cases.jsonl'), JSON.stringify({
    question: 'invoice', evidence: [{ doc: 'billing.rs', quote }], split: 'dev',
  }));
  run('eval-data', 'import', 'cases.jsonl');
  const { trials, best_trial } = run('optimize', join(root, 'benches/retrieval/optimize-code.yaml'));
  assert.equal(trials.length, 7);
  assert.match(trials[best_trial].name, /tokenizer=code/);
  for (const trial of trials) {
    assert.equal(trial.state, 'evaluated', JSON.stringify(trial));
    const expected = trial.name.includes('tokenizer=code') ? 1 : 0;
    assert.equal(trial.values['eval.evidence_recall@context'], expected, trial.name);
  }
  const coverage = run('optimize', join(root, 'benches/retrieval/optimize-code-coverage.yaml'));
  assert.equal(coverage.trials.length, 3);
  for (const trial of coverage.trials) {
    assert.equal(trial.state, 'evaluated', JSON.stringify(trial));
    assert.equal(trial.builds.eval, coverage.trials[0].builds.eval);
  }
  const outline = run('optimize', join(root, 'benches/retrieval/optimize-code-outline.yaml'));
  assert.equal(outline.trials.length, 7);
  assert.equal(outline.trials[0].values['eval.evidence_recall@context'], 0);
  for (const trial of outline.trials.slice(1)) {
    assert.equal(trial.values['eval.evidence_recall@context'], 1, JSON.stringify(trial));
    assert.equal(trial.builds.eval, outline.trials[0].builds.eval);
  }
});

test('outline ranks exact names before parts and returns only scoped code definitions', async (t) => {
  const { cwd, run } = await project(t);
  const docs = join(cwd, 'docs');
  await mkdir(docs);
  await writeFile(join(docs, 'a.rs'), 'fn calculateInvoiceTotal() -> u32 { 42 }');
  await writeFile(join(docs, 'b.rs'), 'fn invoice() { }');
  await writeFile(join(docs, 'info.md'), '# Invoice\nSome text');
  run('init', 'mcp', '.', '--source', docs, '--no-embedding', '--no-ocr', '--code');
  run('build');
  const base = await readFile(join(cwd, 'KnowledgeNestfile.yaml'), 'utf8');
  const config = base.replace('retrieval.keyword', 'retrieval.outline');
  await writeFile(join(cwd, 'outline.yaml'), config);
  const search = (q, ...args) => run('search', q, '--config', 'outline.yaml', ...args).results;
  assert.deepEqual(search('INVOICE').map(r => r.evidence.source.objectId), ['b.rs', 'a.rs']);
  assert.equal(search('INVOICE', '--source-id', 'other').length, 0);
  assert.equal(search('noSuchDefinitionHere').length, 0);
  assert.equal(search('calculateInvoiceTotal')[0].evidence.range.startLine, 1);
});

test('field weights, feedback and both fusion methods honor the source filter', async t => {
  const {cwd, run} = await project(t);
  run('init', 'rag', '.', '--no-llm', '--no-embedding');
  const base = await readFile(join(root, 'benches/retrieval/keyword.yaml'), 'utf8');
  await writeFile(join(cwd, 'KnowledgeNestfile.yaml'), base);
  await mkdir(join(cwd, 'docs'), { recursive: true });
  await writeFile(join(cwd, 'docs/pump.txt'), 'something unrelated');
  await writeFile(join(cwd, 'docs/b.txt'), 'pump valve pump');
  await writeFile(join(cwd, 'docs/c.txt'), 'valve');
  run('build');
  const search = async (steps, ...flags) => {
    const config = base.replace(/    - use: retrieval.keyword[\s\S]*?    - use: context.assemble/,
      steps + '\n    - use: context.adaptive');
    await writeFile(join(cwd, 'probe.yaml'), config);
    return run('search', 'pump', '--config', 'probe.yaml', ...flags);
  };
  const methods = ['    - use: retrieval.bm25f', '    - use: query.feedback'];
  const body = await search(methods[0] + '\n      with: { title_weight: 0 }');
  assert.deepEqual(body.results.map(r => r.document_id), ['docs:b.txt']);
  assert.equal((await search(methods[0])).results.length, 2);
  assert.ok((await search(methods[1])).results.some(r => r.document_id === 'docs:c.txt'));
  for (const method of ['fusion.weighted', 'fusion.dynamic']) {
    const steps = [...methods, '    - use: ' + method].join('\n');
    assert.equal((await search(steps, '--source-id', 'outside')).results.length, 0);
    const data = await search(steps);
    assert.equal(data.results.length, 3);
    assert.equal(data.context.budget_chars, 2000);
    assert.equal((await search(steps, '--budget-chars', '700')).context.budget_chars, 700);
  }
});

test('code references distinguish calls and imports and focus numbered evidence', async t => {
  const {cwd, run} = await project(t);
  const docs = join(cwd, 'docs');
  await mkdir(docs);
  await writeFile(join(docs,'def.rs'), 'fn calculateTotal() {}');
  await writeFile(join(docs,'caller.rs'), 'fn call() {\n  // 日本語\n  calculateTotal();\n}\n');
  await writeFile(join(docs,'import.rs'), 'use crate::calculateTotal;');
  run('init', 'mcp', '.', '--source', docs, '--no-embedding', '--no-ocr', '--code');
  run('build');
  const base = await readFile(join(cwd, 'KnowledgeNestfile.yaml'), 'utf8');
  for (const [kind, file] of [['call', 'caller.rs'], ['import', 'import.rs']]) {
    const config = base.replace(/    - use: retrieval.keyword[\s\S]*?    - use: context.assemble\n      with:/,
      '    - use: retrieval.references\n      with: { kind: ' + kind + ' }\n' +
      '    - use: rerank.code_locality\n    - use: context.code_focus\n      with:\n        radius: 0');
    await writeFile(join(cwd, 'probe.yaml'), config);
    const search = (...flags) => run('search', 'calculateTotal', '--config', 'probe.yaml', ...flags).results;
    const hits = search();
    assert.deepEqual(hits.map(r => r.evidence.source.objectId), [file]);
    assert.equal(search('--source-id', 'outside').length, 0);
    if (kind === 'call') {
      assert.equal(hits[0].evidence.range.startLine, 3);
      assert.equal(hits[0].text.trim(), 'calculateTotal();');
    }
  }
});

test('code focus pads short MCP refs unless around or the budget prevents it', async t => {
  const {cwd, run} = await project(t);
  const docs = join(cwd, 'docs');
  await mkdir(docs);
  await writeFile(join(docs, 'caller.rs'), [
    'fn call() {', '  // ' + 'x'.repeat(140), '  calculateTotal();', '}',
  ].join('\n'));
  run('init', 'mcp', '.', '--source', docs, '--no-embedding', '--no-ocr', '--code');
  const file = join(cwd, 'KnowledgeNestfile.yaml');
  const base = await readFile(file, 'utf8');
  await writeFile(file, base.replace('context.assemble', 'context.code_focus'));
  run('build');
  const client = new Client({name: 'code-focus-test', version: '1'});
  try {
    await client.connect(new StdioClientTransport({
      command: process.execPath, args: [join(root, 'tools/rag/cli.mjs'), 'serve', '--project', cwd],
    }));
    const read = async options => (await client.callTool({
      name: 'knowledge.read', arguments: {ref: 'docs:caller.rs#L3-3', ...options},
    })).content[0].text;
    assert.match(await read({}), /#L1-4/);
    assert.match(await read({around: 0}), /#L3-3/);
    assert.match(await read({max_chars: 100}), /#L3-3[\s\S]*calculateTotal/);
  } finally {
    await client.close();
  }
});

test('code ranges show separate numbered calls and check requested lines', async t => {
  const {cwd, run} = await project(t);
  const docs = join(cwd, 'docs');
  await mkdir(docs);
  await writeFile(join(docs, 'caller.rs'), 'fn example() {\n  calculateTotal();\n\n  reset(); // this long comment ensures the range is clipped at a small read budget\n\n  calculateTotal();\n}\n');
  run('init', 'mcp', '.', '--source', docs, '--no-embedding', '--no-ocr', '--code');
  const file = join(cwd, 'KnowledgeNestfile.yaml');
  const base = await readFile(file, 'utf8');
  await writeFile(file, base.replace('budget_chars:', 'code_ranges: 2\n        budget_chars:'));
  run('build');
  const client = new Client({name: 'code-ranges-test', version: '1'});
  try {
    await client.connect(new StdioClientTransport({
      command: process.execPath, args: [join(root, 'tools/rag/cli.mjs'), 'serve', '--project', cwd],
    }));
    const call = async (name, args) => (await client.callTool({name, arguments: args})).content[0].text;
    const hits = await call('knowledge.search', {query: 'calculateTotal'});
    assert.match(hits, /call\? #L1-3[\s\S]*2\|[\s\S]*call\? #L5-7[\s\S]*6\|/);
    const read = await call('knowledge.read', {refs: ['docs:caller.rs#L1-3', 'docs:caller.rs#L5-9']});
    assert.match(read, /Checked L1-3/);
    assert.match(read, /last line L7/);
    const clipped = await call('knowledge.read', {ref: 'docs:caller.rs#L1-7', max_chars: 100});
    assert.match(clipped, /range incomplete/);
    assert.doesNotMatch(clipped, /Checked L1-7/);
  } finally {
    await client.close();
  }
});

test('range display, padding and read verification can be isolated', async t => {
  const {cwd, run} = await project(t);
  const docs = join(cwd, 'docs');
  await mkdir(docs);
  await writeFile(join(docs, 'caller.rs'), 'fn example() {\n  calculateTotal();\n}\n');
  run('init', 'mcp', '.', '--source', docs, '--no-embedding', '--no-ocr', '--code');
  const file = join(cwd, 'KnowledgeNestfile.yaml');
  const base = await readFile(file, 'utf8');
  run('build');
  for (const [options, range, verify] of [
    [[], null, false],
    [['verify_code_ranges: true'], null, true],
    [['code_ranges: 1', 'verify_code_ranges: false'], '#L1-3', false],
    [['code_ranges: 1', 'code_range_radius: 0'], '#L2', true],
  ]) {
    await writeFile(file, base.replace('budget_chars:', [...options, 'budget_chars:'].join('\n        ')));
    const client = new Client({name: 'range-options', version: '1'});
    try {
      await client.connect(new StdioClientTransport({
        command: process.execPath, args: [join(root, 'tools/rag/cli.mjs'), 'serve', '--project', cwd],
      }));
      const call = async (name, args) => (await client.callTool({name, arguments: args})).content[0].text;
      const hits = await call('knowledge.search', {query: 'calculateTotal'});
      assert.equal(hits.match(/call\? (#L[\d-]+)/)?.[1] ?? null, range);
      const read = await call('knowledge.read', {ref: 'docs:caller.rs#L2-2'});
      assert.equal(read.includes('Checked L2-2'), verify);
      const search = (await client.listTools()).tools.find(tool => tool.name === 'knowledge.search');
      assert.equal(search.description.includes('Check candidate ranges'), verify);
    } finally {
      await client.close();
    }
  }
});

test('optimize checks dev diagnostics and ranks by displayed and answered evidence', async t => {
  const {cwd, run} = await project(t);
  run('init', 'rag', '.', '--no-llm', '--no-embedding');
  const config = await readFile(join(root, 'benches/retrieval/keyword.yaml'), 'utf8');
  await writeFile(join(cwd, 'KnowledgeNestfile.yaml'), config);
  await mkdir(join(cwd, 'docs'), {recursive: true});
  await writeFile(join(cwd, 'docs/a.txt'), 'retrieval engine');
  run('build');
  await writeFile(join(cwd, 'cases.jsonl'), JSON.stringify({
    question: 'retrieval', evidence: [{doc: 'docs:a.txt'}], split: 'dev',
  }));
  run('eval-data', 'import', 'cases.jsonl');
  await writeFile(join(cwd, 'grid.yaml'), `optimize:
  base: KnowledgeNestfile.yaml
  vary:
    - name: layout
      options:
        same: {}
  measure:
    code: { pinpoint: dev.json }
  goal:
    main: code.grounded_recall
`);
  const write = (file, obj) => writeFile(join(cwd, file), JSON.stringify(obj));
  await write('dev.json', [{config: 'KnowledgeNestfile.yaml', folders: ['.']}]);
  await write('run.json', {conditions: {}, runs: 1, tool: {name: 'knowledge-nest'}, repositories: {a: {hash: 'abc'}}});
  const key = {task: 'a', run: 1, split: 'dev'};
  await write('tasks.jsonl', {...key, gold_hunks: 1, hunks_hit: 1, hunks_reached: 1});
  const diag = {...key, file: 'a', hunk: 0, stage: 'shown_hit'};
  await write('diagnostics.jsonl', diag);
  assert.ok(run('optimize', 'plan', 'grid.yaml').measures.code.metrics.includes('shown_hit_rate'));
  assert.equal(run('optimize', 'grid.yaml').trials[0].values['code.grounded_recall'], 1);
  await write('diagnostics.jsonl', {...diag, split: 'test'});
  assert.throws(() => run('optimize', 'validate', 'grid.yaml'), /dev-only/);
  await write('diagnostics.jsonl', {...diag, stage: 'answer_miss'});
  assert.throws(() => run('optimize', 'validate', 'grid.yaml'), /disagree/);
});

test('document fusion retains the first passage of each document', async (t) => {
  const { cwd, run } = await project(t);
  run('init', 'rag', '.', '--no-llm', '--no-embedding');
  const config = await readFile(join(root, 'benches/retrieval/keyword.yaml'), 'utf8');
  await writeFile(join(cwd, 'KnowledgeNestfile.yaml'), config);
  await mkdir(join(cwd, 'docs'), { recursive: true });
  await writeFile(join(cwd, 'docs/a.txt'), 'pump '.repeat(500));
  await writeFile(join(cwd, 'docs/b.txt'), 'pump valve');
  run('build');
  const original = run('search', 'pump').results;
  assert.ok(original.length > 2);
  await writeFile(join(cwd, 'fuse.yaml'), config.replace('    - use: context.assemble',
    '    - use: fusion.document\n    - use: context.assemble'));
  const fused = run('search', 'pump', '--config', 'fuse.yaml').results;
  assert.equal(fused.length, 2);
  assert.deepEqual(fused.map(r => r.evidence.source.objectId),
    [...new Set(original.map(r => r.evidence.source.objectId))]);
  assert.deepEqual(fused[0].evidence, original[0].evidence);
});

test('multi-query adds synonym hits while retaining the original and source scope', async (t) => {
  const { cwd, run } = await project(t);
  run('init', 'rag', '.', '--no-llm', '--no-embedding');
  const config = await readFile(join(root, 'benches/retrieval/keyword.yaml'), 'utf8');
  await writeFile(join(cwd, 'KnowledgeNestfile.yaml'), config);
  await mkdir(join(cwd, 'docs'), { recursive: true });
  await writeFile(join(cwd, 'docs/a.txt'), 'automobile');
  await writeFile(join(cwd, 'docs/b.txt'), 'car');
  await writeFile(join(cwd, 'docs/c.txt'), 'vehicle');
  run('build');
  const multi = config.replace('    - use: retrieval.keyword', `    - use: query.expand
      with:
        strategy: synonyms
        max_queries: 2
        synonyms: |
          automobile => car
          automobile => vehicle
    - use: retrieval.multi_query`);
  const candidate = join(cwd, 'multi.yaml');
  const search = (...args) => run('search', 'automobile', '--config', candidate, ...args);
  await writeFile(candidate, multi);
  const found = search();
  assert.equal(found.query, 'automobile');
  assert.deepEqual(found.results.map(r => r.evidence.source.objectId), ['a.txt', 'b.txt']);
  assert.equal(search('--source-id', 'other').results.length, 0);
  await writeFile(candidate, multi.replace('retrieval.multi_query', 'retrieval.keyword'));
  assert.throws(() => search(), /ARG_CONFLICT/);
  await writeFile(candidate, multi.replace('automobile => car', 'broken'));
  assert.throws(() => search(), /ARG_RANGE/);
});
test('optimize honors each measure dataset tag and keeps the active selection', async (t) => {
  const { cwd, run } = await project(t);
  run('init', 'rag', '.', '--no-llm', '--no-embedding');
  await mkdir(join(cwd, 'docs'), { recursive: true });
  await writeFile(join(cwd, 'docs/a.txt'), 'blueberry');
  await writeFile(join(cwd, 'docs/b.txt'), 'avocado');
  run('build');
  for (const [tag, doc] of [['fruit', 'a.txt'], ['other', 'b.txt']]) {
    await writeFile(join(cwd, 'case.jsonl'), JSON.stringify({
      question: 'blueberry', evidence: [{ doc: 'docs:' + doc }], split: 'dev',
    }));
    const { id } = run('eval-data', 'import', 'case.jsonl');
    run('eval-data', 'tag', tag, id);
  }
  run('eval-data', 'use', 'other');
  const before = await readFile(join(cwd, 'KnowledgeNestfile.yaml'), 'utf8');
  await writeFile(join(cwd, 'tags.yaml'), `optimize:
  base: KnowledgeNestfile.yaml
  vary:
    - name: layout
      options:
        unchanged: {}
  measure:
    a: { data: fruit, split: dev }
    b: { data: other, split: dev }
  goal:
    main: a.evidence_recall@context
    tie: b.evidence_recall@context
`);
  const { trials } = run('optimize', 'tags.yaml');
  assert.equal(trials.length, 2);
  for (const trial of trials) {
    assert.equal(trial.values['a.evidence_recall@context'], 1);
    assert.equal(trial.values['b.evidence_recall@context'], 0);
  }
  assert.equal(await readFile(join(cwd, 'KnowledgeNestfile.yaml'), 'utf8'), before);
});

test('spelling and expansion can be optimized independently without rewriting evidence', async (t) => {
  const { cwd, run } = await project(t);
  run('init', 'rag', '.', '--no-llm', '--no-embedding');
  const config = await readFile(join(root, 'benches/retrieval/keyword.yaml'), 'utf8');
  const file = join(cwd, 'KnowledgeNestfile.yaml');
  await writeFile(file, config);
  await mkdir(join(cwd, 'docs'), { recursive: true });
  const examples = [
    ['colour の選択方法', 'color'],
    ['ログインの手順', 'サインイン'],
    ['配色の変更手順', 'colour'],
    ['サーバの設定', 'サーバー'],
  ];
  const cases = [];
  for (const [i, [body, question]] of examples.entries()) {
    await writeFile(join(cwd, 'docs', i + '.txt'), body);
    cases.push(JSON.stringify({ question, evidence: [{ doc: 'docs:' + i + '.txt' }], split: 'dev' }));
  }
  const base = run('build');
  await writeFile(join(cwd, 'cases.jsonl'), cases.join('\n'));
  run('eval-data', 'import', 'cases.jsonl');
  const instruction = join(root, 'benches/retrieval/optimize-spelling.yaml');
  const plan = run('optimize', 'plan', instruction);
  const { trials, best_trial } = run('optimize', instruction);
  assert.equal(plan.trial_count, 7);
  assert.equal(plan.max_rebuilds, 3);
  assert.equal(trials.length, 7);
  const canonical = trials[4].builds.eval;
  assert.notEqual(canonical, base.build_id);
  assert.deepEqual(trials.map(t => t.builds.eval), [base.build_id, base.build_id, base.build_id, base.build_id, canonical, canonical, canonical]);
  const recall = n => trials[n].values['eval.evidence_recall@context'];
  assert.ok(recall(2) > recall(0));
  assert.ok(recall(4) > recall(0));
  assert.ok(recall(best_trial) > Math.max(recall(2), recall(4)));
  assert.equal(recall(best_trial), 1);
  assert.equal(run('eval').build_id, base.build_id);
  const original = run('search', 'colour', '--build', base.build_id).results[0];
  const hit = run('search', 'color', '--build', canonical).results[0];
  assert.equal(hit.text, examples[0][0]);
  for (const field of ['source', 'range', 'byteRange']) assert.deepEqual(hit.evidence[field], original.evidence[field]);
  assert.deepEqual(hit.range, original.range);
  assert.equal(run('search', 'colour', '--build', canonical).results[0].text, hit.text);

  const trial = await readFile(join(cwd, '.knowledge-nest/trials/optimize-spelling/eval-005.yaml'), 'utf8');
  // A redundant synonym must not consume the only slot for a new query.
  const scoped = trial.replace('max_queries: 3', 'max_queries: 2').replace('サインイン => ログイン', 'colour => color');
  await writeFile(join(cwd, 'candidate.yaml'), scoped);
  const results = run('search', 'colour', '--config', 'candidate.yaml', '--build', canonical).results;
  assert.ok(results.some(r => r.text === examples[2][0]));
  await writeFile(file, scoped);
  const info = run('optimize', 'inspect');
  assert.equal(info.current.index[0].rule_counts.canonicalize, 2);
  assert.equal(info.current.search[1].rule_counts.synonyms, 2);
  assert.ok(!JSON.stringify(info).includes('colour => color'));
  await writeFile(join(cwd, 'bad.yaml'), scoped.replace('サーバ => サーバー', 'color => colour'));
  assert.throws(() => run('build', '--config', 'bad.yaml'), /ARG_RANGE/);
});
