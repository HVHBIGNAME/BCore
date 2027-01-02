const get = id => document.getElementById(id);
const panel = get('branches');
const search = get('search');
const list = get('categories');
const statuses = ['done', 'partial', 'planned'];
const expanded = new Set();
const filters = new Map();
let groups = [], strings, dictionary, request;
let pendingLink = location.hash;

function filter() {
  const query = search.value.trim().toLocaleLowerCase(document.documentElement.lang);
  const matches = text => text.toLocaleLowerCase(document.documentElement.lang).includes(query);
  let total = 0;
  for (const row of list.children) {
    const category = matches(row.querySelector('.branch-title').textContent);
    const visible = [...row.querySelectorAll('li')].filter(li => category || matches(li.firstChild.textContent));
    row.hidden = !visible.length;
    row.open = query ? !row.hidden : expanded.has(row.id);
    const active = filters.get(row.id) || 'all';
    const count = status => visible.filter(li => status === 'all' || li.dataset.status === status).length;
    const selected = count(active) ? active : 'all';
    total += count(selected);
    for (const button of row.querySelectorAll('button')) {
      const n = count(button.value);
      button.hidden = !n;
      button.textContent = `${strings[button.value]} · ${n}`;
      button.setAttribute('aria-pressed', button.value === selected);
    }
    for (const li of row.querySelectorAll('li')) {
      li.hidden = !visible.includes(li) || (selected !== 'all' && li.dataset.status !== selected);
    }
  }
  get('matches').textContent = query ? total : '';
  get('empty').hidden = total > 0;
}

function branch({id, name, source, items}) {
  const row = get('branch-template').content.firstElementChild.cloneNode(true);
  const find = selector => row.querySelector(selector);
  row.id = `branch-${id}`;
  const title = strings.categories[name] ?? name;
  find('.branch-title').textContent = title;
  find('.source').href = `https://github.com/HVHBIGNAME/BCore/blob/main/${source}`;
  find('.permalink').href = `#${row.id}`;
  find('.permalink').title = `${strings.link}: ${title}`;
  find('.permalink').setAttribute('aria-label', find('.permalink').title);
  const counts = statuses.map(status => items.filter(item => item.status === status).length);
  counts.forEach((n, i) => find('.meter').children[i].style.width = `${100*n/items.length}%`);
  find('.fraction').textContent = `${counts[0]} / ${items.length}`;
  find('.fraction').setAttribute('aria-label', `${strings.done}: ${counts[0]} / ${items.length}`);
  row.ontoggle = () => {
    if (!search.value.trim() && row.isConnected) {
      if (row.open) expanded.add(row.id);
      else expanded.delete(row.id);
    }
  };
  if (!dictionary) return row;
  const text = dictionary[id];
  find('.note').textContent = text._note;
  find('.filters').setAttribute('aria-label', title);
  for (const status of ['all', ...statuses]) {
    const button = document.createElement('button');
    button.value = status;
    button.onclick = () => {
      filters.set(row.id, status);
      filter();
    };
    find('.filters').append(button);
  }
  for (const item of items) {
    const li = document.createElement('li');
    li.dataset.status = item.status;
    const label = document.createElement('span');
    label.textContent = text[item.id];
    const badge = document.createElement('small');
    badge.textContent = strings[item.status];
    li.append(label, badge);
    find('.tasks').append(li);
  }
  return row;
}

function followLink() {
  const row = get(pendingLink.slice(1));
  if (!row?.classList.contains('branch')) return;
  panel.open = true;
  search.value = '';
  expanded.add(row.id);
  if (dictionary) {
    pendingLink = '';
    filter();
    row.scrollIntoView();
  }
}

async function load() {
  if (!panel.open || !groups.length || dictionary || request) return;
  const controller = new AbortController();
  request = controller;
  get('task-error').hidden = true;
  list.setAttribute('aria-busy', 'true');
  try {
    const res = await fetch(`./tasks/${document.documentElement.lang}.json`, {signal: controller.signal, cache: 'no-cache'});
    if (!res.ok) throw new Error(res.statusText);
    const labels = await res.json();
    if (controller.signal.aborted) return;
    if (groups.some(g => !labels[g.id]?._note || g.items.some(i => !labels[g.id][i.id]))) {
      throw new Error('Incomplete task dictionary');
    }
    dictionary = labels;
    list.replaceChildren(...groups.map(branch));
    search.disabled = false;
    filter();
    followLink();
  } catch (error) {
    if (!controller.signal.aborted) get('task-error').hidden = false;
  } finally {
    if (request === controller) {
      request = null;
      list.removeAttribute('aria-busy');
    }
  }
}

export function renderBranches(categories, text) {
  request?.abort();
  request = dictionary = null;
  groups = categories;
  strings = text;
  get('branch-count').textContent = groups.length;
  search.placeholder = text.search;
  search.setAttribute('aria-label', text.search);
  search.disabled = true;
  get('empty').hidden = get('task-error').hidden = true;
  list.replaceChildren(...groups.map(branch));
  if (pendingLink.startsWith('#branch-')) panel.open = true;
  load();
}

search.oninput = () => { filters.clear(); filter(); };
panel.ontoggle = load;
get('task-error').querySelector('button').onclick = load;
window.addEventListener('hashchange', () => {
  pendingLink = location.hash;
  followLink();
});
