import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { test } from 'node:test';
import { promisify } from 'node:util';

const root = resolve(import.meta.dirname, '..');
const cli = join(root, 'tools/rag/cli.mjs');

test('shared spelling rules follow the vector build and the extracted draft stays separate', async t => {
  const cwd = await mkdtemp(join(tmpdir(), 'nest-dictionary-'));
  t.after(() => rm(cwd, { recursive: true, force: true }));
  const run = async (...args) => {
    const { stdout } = await promisify(execFile)(process.execPath, [cli, ...args, '--json'], { cwd })
      .catch(error => { throw new Error(error.stdout || error.message); });
    return JSON.parse(stdout).data;
  };
  const embedded = [];
  const prompts = [];
  const server = createServer(async (req, res) => {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const body = JSON.parse(Buffer.concat(chunks));
    res.setHeader('content-type', 'application/json');
    if (req.url === '/api/embed') {
      embedded.push(...body.input);
      res.end(JSON.stringify({ embeddings: body.input.map(s => s.includes('color') ? [1, 0] : [0, 1]) }));
    } else {
      prompts.push(body.messages[1].content);
      const content = {
        canonicalize: [{from:'colour',to:'color'}, {from:'login',to:'signin'}],
        synonyms: [{from:'colour',to:'color'}, {from:'unknown',to:'color'}, {from:'login',to:'signin'}],
      };
      // These occur in separate examples, never as a question and its own evidence.
      if (prompts.length > 1) content.synonyms.push({ from: 'colour', to: 'signin' });
      res.end(JSON.stringify({ done:true, message:{ content: JSON.stringify(content) } }));
    }
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  t.after(() => server.close());
  await run('init', 'rag', '.', '--no-llm', '--no-embedding');
  const base = (await readFile(join(root, 'benches/retrieval/hybrid.yaml'), 'utf8'))
    .replaceAll('11434', String(server.address().port)).replace('model: null', 'model: test');
  const file = join(cwd, 'KnowledgeNestfile.yaml');
  await writeFile(file, base);
  await mkdir(join(cwd, 'docs'), { recursive: true });
  await writeFile(join(cwd, 'docs/a.txt'), 'colour login');
  await writeFile(join(cwd, 'docs/b.txt'), 'color signin');
  const baseline = await run('build');
  const dictionary = join(cwd, 'dictionary.yaml');
  const draft = await run('dictionary', 'extract', '--model', 'answerer', '--output', 'dictionary.yaml');
  assert.equal(draft.canonicalize, 1);
  assert.equal(draft.synonyms, 1);
  assert.equal(draft.discarded, 3);
  assert.equal(prompts.length, 1);
  assert.match(prompts[0], /colour login/);
  assert.equal(await readFile(file, 'utf8'), base);
  await assert.rejects(run('dictionary', 'extract', '--model', 'answerer', '--output', 'dictionary.yaml'));
  assert.equal(prompts.length, 1);
  await writeFile(join(cwd, 'cases.jsonl'), JSON.stringify({
    question: 'login', evidence: [{ doc: 'docs:a.txt' }], split: 'dev',
  }));
  const template = join(root, 'benches/retrieval/optimize-shared-dictionary.yaml');
  const config = base.replace('tokenizer: lindera', 'tokenizer: lindera\n        dictionary_file: dictionary.yaml')
    .replace('document_prefix:', 'dictionary_file: dictionary.yaml\n        document_prefix:');
  await writeFile(file, config);
  embedded.length = 0;
  const updated = await run('build');
  assert.notEqual(updated.build_id, baseline.build_id);
  assert.deepEqual(embedded, ['検索文書: color login']);
  assert.equal((await run('optimize', 'inspect')).current.index[1].rule_counts.canonicalize, 1);
  const result = await run('search', 'colour');
  assert.equal(embedded.at(-1), '検索クエリ: color');
  assert.ok(result.results.some(hit => hit.text === 'colour login'));
  await writeFile(dictionary, 'canonicalize: |\n  colour => hue\nsynonyms: |\n  login => signin\n');
  await run('search', 'colour', '--build', updated.build_id);
  assert.equal(embedded.at(-1), '検索クエリ: color');
  const next = await run('build');
  assert.notEqual(next.build_id, updated.build_id);
  assert.equal(embedded.at(-1), '検索文書: hue login');
  await run('search', 'colour');
  assert.equal(embedded.at(-1), '検索クエリ: hue');
  await writeFile(file, base);
  await run('build');
  await run('eval-data', 'import', 'cases.jsonl');
  const complete = await run('eval');
  const plan = await run('optimize', 'plan', template);
  assert.equal(plan.trials.length, 9);
  assert.deepEqual(plan.trials.map(t => t.rebuild_from), [
    null, null, null, 'index', 'index', 'index', 'index', 'index', 'index',
  ]);
  const { trials } = await run('optimize', template);
  assert.equal(trials.length, plan.trials.length);
  for (const trial of trials) assert.equal(trial.state, 'evaluated', JSON.stringify(trial));
  assert.equal(new Set(trials.map(trial => trial.builds.eval)).size, 4);
  // Force vocabulary misses, one with whole-document evidence and one quoted.
  const keyword = base.replace(/    - use: retrieval.vector[\s\S]*?(?=    - use: context.assemble)/, '');
  await writeFile(file, keyword);
  await writeFile(join(cwd, 'docs/c.txt'), 'hidden');
  await run('build');
  await writeFile(join(cwd, 'failures.jsonl'), [
    { question: 'login', evidence: [{ doc: 'docs:b.txt' }], split: 'dev' },
    { question: 'colour', evidence: [{ doc: 'docs:b.txt', quote: 'color' }], split: 'dev' },
    { question: 'login recovered', evidence: [{ doc: 'docs:a.txt' }], split: 'dev' },
    { question: 'heldout', evidence: [{ doc: 'docs:c.txt' }], split: 'test' },
  ].map(row => JSON.stringify(row)).join('\n'));
  const imported = await run('eval-data', 'import', 'failures.jsonl');
  await run('eval-data', 'use', imported.id);
  const dev = await run('eval');
  const extract = id => run('dictionary', 'extract', '--report', id, '--model', 'answerer',
    '--output', 'missed.yaml');
  const heldout = await run('eval', '--split', 'test');
  await assert.rejects(extract(complete.id), /NO_RETRIEVAL_MISSES/);
  await assert.rejects(extract(heldout.id), /development report/);
  assert.equal(prompts.length, 1);
  const failed = await extract(dev.id);
  assert.equal(failed.report_id, dev.id);
  assert.equal(failed.sampled_misses, 2);
  assert.equal(failed.canonicalize, 1);
  assert.equal(failed.synonyms, 1);
  assert.equal(failed.discarded, 4);
  assert.deepEqual(JSON.parse(prompts.at(-1)).sort((a, b) => a.question.localeCompare(b.question)), [
    { question: 'colour', evidence: 'color' },
    { question: 'login', evidence: 'color signin' },
  ]);
  await writeFile(file, config);
  await writeFile(dictionary, 'canonicalize: |\n  a => b\n  b => a\n');
  await assert.rejects(run('validate'));
});

test('mine the entire corpus and select only incremental improvements on dev', async t => {
  const cwd = await mkdtemp(join(tmpdir(), 'nest-mine-'));
  t.after(() => rm(cwd, { recursive: true, force: true }));
  const run = async (...args) => {
    const { stdout } = await promisify(execFile)(process.execPath, [cli, ...args, '--json'], { cwd })
      .catch(error => { throw new Error(error.stdout || error.message); });
    return JSON.parse(stdout).data;
  };
  await run('init', 'rag', '.', '--no-llm', '--no-embedding');
  const file = join(cwd,'KnowledgeNestfile.yaml');
  await writeFile(file, await readFile(join(root,'benches/retrieval/keyword.yaml'),'utf8'));
  await mkdir(join(cwd,'docs'), {recursive:true});
  for (let i=0;i<16;i++) {
    const marker = i===0 ? 'signin' : i===1 ? 'refund' : 'none';
    await writeFile(join(cwd,'docs',i+'.txt'),
      marker + ' ' + 'padding '.repeat(150) + (i<14 ? 'サーバー' : 'サーバ 検索拡張生成（RAG） get_user 日本（NPB） 企業集団（XXX）'));
  }
  await run('build');
  const mine = await run('dictionary','extract','--corpus','--output','all.yaml');
  assert.equal(mine.scanned_documents,16);
  const body = await readFile(join(cwd,'all.yaml'),'utf8');
  assert.match(body,/サーバ => サーバー/);
  assert.match(body,/RAG => 検索拡張生成/);
  assert.match(body,/get user => get_user/);
  assert.doesNotMatch(body,/日本 => NPB|企業集団 => XXX/);
  await assert.rejects(run('dictionary','extract','--corpus','--output','all.yaml'));
  await writeFile(join(cwd,'data.jsonl'), ['login','repayment','heldout'].map((question,i) =>
    JSON.stringify({question,split:i===2?'test':'dev',evidence:[{doc:'docs:'+i+'.txt'}]})).join('\n'));
  await run('eval-data','import','data.jsonl');
  const before = await readFile(file,'utf8');
  await writeFile(join(cwd,'in.yaml'),'synonyms: |\n  login => signin\n  login => signin\n  repayment => refund\n  login => absentword\n  heldout => none\n');
  const report=await run('optimize','dictionary','in.yaml','--output','out.yaml');
  assert.equal(report.total,4);
  assert.equal(report.matched,3);
  assert.equal(report.kept,2);
  assert.equal(report.best,1);
  assert.ok(report.trials.some(t=>t.rules.length===1 && t.rules[0]===1));
  const out=await readFile(join(cwd,'out.yaml'),'utf8');
  assert.match(out,/login => signin/);
  assert.match(out,/repayment => refund/);
  assert.doesNotMatch(out,/heldout|absentword/);
  assert.equal(await readFile(file,'utf8'),before);
  await assert.rejects(run('optimize','dictionary','in.yaml','--output','out.yaml'));
  await writeFile(join(cwd,'spelling.yaml'),'canonicalize: |\n  login => signin\n');
  const spelling=await run('optimize','dictionary','spelling.yaml','--output','spelled.yaml','--name','spelling');
  assert.equal(spelling.kept,1);
  assert.notEqual(spelling.trials[1].build,spelling.trials[0].build);
  assert.equal((await run('eval')).build_id,spelling.trials[0].build);
  const empty=await run('optimize','dictionary','all.yaml','--output','empty.yaml');
  assert.equal(empty.kept,0);
  assert.equal(empty.output,null);
  await assert.rejects(readFile(join(cwd,'empty.yaml')),{code:'ENOENT'});
});
