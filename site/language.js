import { locales } from './locales.js';

const key = 'bcore.site.language';

function automatic() {
  for (const locale of navigator.languages?.length ? navigator.languages : [navigator.language]) {
    const lang = locale.toLowerCase().split(/[-_]/)[0];
    if (Object.hasOwn(locales, lang)) return lang;
  }
  return 'en';
}

export function initLanguage(render) {
  const select = document.querySelector('#language');
  select.replaceChildren(new Option('', 'auto'));
  for (const [lang, text] of Object.entries(locales)) {
    const option = new Option(text.language, lang);
    option.lang = lang;
    select.add(option);
  }
  try {
    const saved = localStorage.getItem(key);
    if (Object.hasOwn(locales, saved)) select.value = saved;
  } catch { /* Storage is optional in private windows. */ }

  function apply() {
    const lang = select.value === 'auto' ? automatic() : select.value;
    const text = locales[lang];
    document.documentElement.lang = lang;
    select.setAttribute('aria-label', text.choose);
    select.options[0].text = `${text.auto} · ${automatic().toUpperCase()}`;
    for (const el of document.querySelectorAll('[data-i18n]')) {
      const value = text[el.dataset.i18n];
      if (typeof value === 'string') el.textContent = value;
    }
    render(lang, text);
  }
  select.addEventListener('change', () => {
    try {
      if (select.value === 'auto') localStorage.removeItem(key);
      else localStorage.setItem(key, select.value);
    } catch { /* Keep the choice for the current page. */ }
    apply();
  });
  window.addEventListener('languagechange', apply);
  window.addEventListener('pageshow', event => {
    if (!event.persisted) return;
    try {
      const saved = localStorage.getItem(key);
      select.value = Object.hasOwn(locales, saved) ? saved : 'auto';
    } catch { /* Leave the restored selection intact. */ }
    apply();
  });
  apply();
}
