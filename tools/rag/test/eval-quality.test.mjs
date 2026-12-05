import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';

import { parse, stringify } from 'yaml';

const cli = fileURLToPath(new URL('../cli.mjs', import.meta.url));
const runNode = promisify(execFile);

// docs/eval.md, 12.1: generate for a purpose, check with a model, profile, and pick cases to review.
test('generates for a purpose, checks with a model, profiles and picks cases to review', { timeout: 60_000 }, async (t) => {
  const root = await mkdtemp(join(tmpdir(), 'knowledge-nest-eval-quality-'));
  t.after(() => rm(root, { recursive: true, force: true, maxRetries: 5 }));
  const prompts = [];
  // The fake model tells the three requests apart by their input: excerpts to write cases from,
  // questions to answer without documents, and cases with quotes to judge.
  const reply = (system, input) => {
    if (input[0]?.text !== undefined) {
      return { cases: input.map(({ doc, text }, index) => ({
        question: doc + ' について知りたい',
        user: index % 2 === 0 ? '保守担当者' : '新任者',
        answer: 'fact',
        kind: 'paraphrase',
        evidence: [{ doc, quote: text.split('\n')[0] }],
      })) };
    }
    if (input[0]?.quotes === undefined) {
      return { answers: input.map(({ id }, index) => ({ id, answer: index === 0 ? '毎月' : 'UNKNOWN' })) };
    }
    return { verdicts: input.map(({ id }, index) => ({
      id,
      answerable: 'yes',
      natural: true,
      kind_ok: index !== 1,
      answer_ok: true,
      closed_book_correct: index === 0,
      note: index === 1 ? '言い換えになっていない' : '',
    })) };
  };
  const server = createServer(async (request, response) => {
    const body = [];
    for await (const chunk of request) body.push(chunk);
    const { messages } = JSON.parse(Buffer.concat(body));
    prompts.push(messages[0].content);
    response.setHeader('content-type', 'application/json');
    const content = reply(messages[0].content, JSON.parse(messages[1].content));
    response.end(JSON.stringify({ done: true, message: { content: JSON.stringify(content) } }));
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  t.after(() => new Promise((resolve) => server.close(resolve)));
  const env = { ...process.env, KNOWLEDGE_NEST_GLOBAL_CONFIG: join(root, 'global.yaml') };
  const run = (...args) => runNode(process.execPath, [cli, ...args], { cwd: root, env, encoding: 'utf8', timeout: 20_000 });
  const json = async (...args) => JSON.parse((await run('--project', 'kb', ...args, '--json')).stdout).data;
  const rejects = (promise, code) => assert.rejects(promise, (error) => JSON.parse(error.stdout).errors[0].code === code);

  await run('init', 'mcp', 'kb');
  const docs = join(root, 'kb', 'docs');
  await Promise.all([
    writeFile(join(docs, 'pump.txt'), 'ポンプの点検は毎月最初の営業日に行う。\n'),
    writeFile(join(docs, 'filter.txt'), 'フィルターは6か月ごとに交換する。\n'),
    writeFile(join(docs, 'valve.txt'), 'バルブの締め付けは年に1回確かめる。\n'),
  ]);
  const configPath = join(root, 'kb', 'KnowledgeNestfile.yaml');
  const config = parse(await readFile(configPath, 'utf8'));
  config.models = { writer: { provider: 'ollama', kind: 'chat', model: 'testing', base_url: 'http://127.0.0.1:' + server.address().port } };
  config['eval-data'] = {
    generate: {
      model: 'writer',
      purpose: '設備の点検と修理の手順を探す',
      users: [{ name: '保守担当者', share: 0.5 }, { name: '新任者', share: 0.5, note: '用語に慣れていない' }],
      categories: { answer: { fact: 1 } },
    },
    check: { model: 'writer', closed_book: true },
  };
  await writeFile(configPath, stringify(config));
  assert.equal((await json('validate')).valid, true);
  await json('build');

  const generated = await json('eval-data', 'generate', '--count', '3');
  assert.equal(generated.generated, 3);
  assert.deepEqual(generated.shares.user, { 保守担当者: { target: 0.5, share: 2 / 3 }, 新任者: { target: 0.5, share: 1 / 3 } });
  assert.match(prompts[0], /設備の点検と修理の手順を探す/u);
  assert.match(prompts[0], /用語に慣れていない/u);
  const made = (await json('eval-data', 'show', generated.id)).cases;
  assert.deepEqual(made.map(({ categories }) => categories.answer), ['fact', 'fact', 'fact']);
  assert.ok(made.every(({ state, checks }) => state === 'generated' && typeof checks.overlap === 'number'));
  assert.equal(made[0].generation.provider_model, 'ollama:testing');

  // The dataset in use is checked when none is named; a second check finds nothing new.
  const checked = await json('eval-data', 'check');
  assert.equal(checked.checked, 3);
  assert.deepEqual(checked.verdicts, { check: 1, closed_book: 1, ok: 2 });
  await rejects(json('eval-data', 'check'), 'EVAL_DATA_REQUIRED');
  const cases = (await json('eval-data', 'show', checked.id)).cases;
  assert.deepEqual(cases.map(({ checks }) => [checks.agent.verdict, checks.closed_book]), [['ok', true], ['check', false], ['ok', false]]);
  assert.equal(cases[0].checks.closed_book_answer, '毎月');

  const profile = await json('eval-data', 'profile');
  assert.equal(profile.cases, 3);
  assert.deepEqual(profile.checks, { verdicts: { check: 1, ok: 2 }, closed_book: 1 });
  assert.deepEqual(profile.models, { generated_by: ['ollama:testing'], checked_by: ['ollama:testing'], same: true });
  assert.equal(profile.coverage.covered, 3);

  // The review takes the cases the check flagged, and none more with --sample 0.
  const output = join(root, 'review.jsonl');
  await json('eval-data', 'export', checked.id, '--output', output, '--review', '--sample', '0');
  const review = (await readFile(output, 'utf8')).split('\n').filter(Boolean).map((line) => JSON.parse(line));
  assert.deepEqual(review.map(({ id }) => id).sort(), [cases[0].id, cases[1].id].sort());
});
