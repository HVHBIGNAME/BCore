import { initLanguage } from './language.js';
import { island } from './island.js';

const byId = id => document.getElementById(id);
const command = byId('command');
command.textContent = 'cargo run -p bcore --release --locked -- --host 127.0.0.1 --view-distance 2';
const motion = byId('motion');
const animate = island(byId('island'));
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
let paused = reduced.matches;
let strings, data, copyTimer;

function updateMotion() {
  const label = paused ? strings.play : strings.pause;
  motion.title = label;
  motion.setAttribute('aria-label', label);
  motion.setAttribute('aria-pressed', String(paused));
  document.documentElement.classList.toggle('paused', paused);
  animate(!paused);
}
motion.addEventListener('click', () => {
  paused = !paused;
  updateMotion();
});
reduced.addEventListener('change', () => {
  paused = reduced.matches;
  updateMotion();
});

function renderProgress() {
  if (data === undefined) return;
  if (!data) {
    byId('percent').textContent = '—';
    byId('unavailable').hidden = false;
    document.querySelectorAll('.tracker > :not(.heading, #unavailable)').forEach(el => el.hidden = true);
    return;
  }
  byId('version').textContent = data.minecraft;
  const counts = {done: 0, partial: 0, planned: 0};
  const rows = data.categories.map(({name, items}) => {
    const row = document.createElement('div');
    const title = document.createElement('span');
    title.textContent = strings.categories[name] ?? name;
    const bar = document.createElement('progress');
    bar.setAttribute('aria-label', `${title.textContent}: ${strings.done}`);
    bar.max = items.length;
    bar.value = items.filter(item => item.status === 'done').length;
    const count = document.createElement('span');
    count.textContent = `${bar.value} / ${bar.max}`;
    row.append(title, bar, count);
    for (const {status} of items) counts[status]++;
    return row;
  });
  byId('categories').replaceChildren(...rows);
  const total = counts.done + counts.partial + counts.planned;
  byId('percent').textContent = new Intl.NumberFormat(document.documentElement.lang, {
    style: 'percent', maximumFractionDigits: 0
  }).format(counts.done / total);
  const segments = byId('bar').children;
  Object.values(counts).forEach((value,i) => {
    byId(['completed','partial','planned'][i]).textContent = value;
    segments[i].style.width = `${100 * value / total}%`;
  });
}

initLanguage((lang, text) => {
  strings = text;
  document.title = `BCore · ${text.progress}`;
  document.querySelector('meta[name=description]')?.setAttribute('content', text.description);
  updateMotion();
  renderProgress();
});

fetch('./tracker.json', {cache: 'no-cache'})
  .then(response => {
    if (!response.ok) throw new Error(response.statusText);
    return response.json();
  })
  .then(result => { data = result; renderProgress(); })
  .catch(() => { data = null; renderProgress(); });

byId('copy').addEventListener('click', async () => {
  const text = byId('copy');
  byId('manual').hidden = true;
  clearTimeout(copyTimer);
  try {
    await navigator.clipboard.writeText(command.textContent);
    text.textContent = strings.copied;
  } catch {
    const range = document.createRange();
    range.selectNodeContents(command);
    window.getSelection().removeAllRanges();
    window.getSelection().addRange(range);
    byId('manual').hidden = false;
  }
  copyTimer = setTimeout(() => { text.textContent = strings.copy; }, 2500);
});
