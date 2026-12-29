// help domain module (native ES module, split from legacy app.js).
import { S, helpContent } from './state.js';

export function showHelp(topic) {
  S._helpCurrentTopic = topic;
  const content = helpContent[topic];
  if (!content) return;

  S._helpCurrentLang = getCurrentLang();

  const modal = document.getElementById('help-modal');
  modal.style.display = 'flex';

  renderHelpContent(content, S._helpCurrentLang);
  
  // Update lang buttons
  document.querySelectorAll('.help-lang-btn').forEach(btn => {
    btn.classList.toggle('active', btn.dataset.lang === S._helpCurrentLang);
  });
}

export function switchHelpLang(lang) {
  S._helpCurrentLang = lang;
  const content = helpContent[S._helpCurrentTopic];
  if (!content) return;
  
  renderHelpContent(content, lang);
  
  document.querySelectorAll('.help-lang-btn').forEach(btn => {
    btn.classList.toggle('active', btn.dataset.lang === lang);
  });
}

export function renderHelpContent(content, lang) {
  const body = document.getElementById('help-modal-body');
  const data = content[lang] || content['en'];
  const isRTL = lang === 'fa' || lang === 'ar';
  
  body.innerHTML = `
    <div class="${isRTL ? 'help-rtl' : ''}">
      <div class="help-title">${data.title}</div>
      ${data.body}
    </div>
  `;
}

export function closeHelp() {
  document.getElementById('help-modal').style.display = 'none';
}
