import assert from 'node:assert/strict';
import { readFileSync, readdirSync, statSync } from 'node:fs';

const root = new URL('../', import.meta.url);
const read = file => readFileSync(new URL(`site/${file}`, root), 'utf8');
const { locales } = await import(`data:text/javascript;charset=utf-8,${encodeURIComponent(read('locales.js'))}`);
const { categories } = JSON.parse(read('tracker.json'));
const languages = Object.keys(locales);
const ids = categories.map(group => group.id);
const statuses = ['done', 'partial', 'planned'];
const keys = ['all', 'search', 'link', ...statuses];
for (const file of ['index.html', 'admin.html']) {
  for (const match of read(file).matchAll(/data-i18n="([^"]+)"/g)) keys.push(match[1]);
}
assert.deepEqual(readdirSync(new URL('site/tasks/', root)).sort(), languages.map(lang => `${lang}.json`).sort());

function checkIds(values) {
  assert.ok(values.length);
  assert.equal(new Set(values).size, values.length, `Duplicate id in ${values}`);
  for (const id of values) assert.match(id, /^[a-z0-9-]+$/);
}

checkIds(ids);
for (const { items, source } of categories) {
  checkIds(items.map(item => item.id));
  assert.ok(statSync(new URL(source, root)).isFile(), source);
  for (const item of items) assert.ok(statuses.includes(item.status), item.id);
}
for (const [lang, text] of Object.entries(locales)) {
  const tasks = JSON.parse(read(`tasks/${lang}.json`));
  assert.deepEqual(Object.keys(tasks).sort(), [...ids].sort(), lang);
  for (const key of keys) assert.ok(text[key]?.trim(), `${lang}: ${key}`);
  for (const { id, name, items } of categories) {
    assert.ok(text.categories[name]?.trim(), `${lang}: ${name}`);
    const expected = ['_note', ...items.map(item => item.id)];
    assert.deepEqual(Object.keys(tasks[id]).sort(), expected.sort(), `${lang}: ${id}`);
    for (const key of expected) assert.ok(tasks[id][key]?.trim(), `${lang}: ${id}.${key}`);
  }
}
console.log(`Checked ${languages.length} languages, ${ids.length} sections and ${categories.flatMap(g => g.items).length} tasks.`);
