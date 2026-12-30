/* Renders RELEASE.md as the changelog page. Kept dependency-free and built
   with createElement/textContent: the source is our own repository file, but
   there is no reason to route Markdown through innerHTML. The section ids
   (`section-N`) match the ones site.js derives for cross-page search from
   index.html. */
(() => {
  'use strict';

  const SOURCE = 'https://raw.githubusercontent.com/cruciblerust/crucible/main/RELEASE.md';
  const container = document.getElementById('changelog-entries');
  if (!container) return;

  const INLINE = /`([^`]+)`|\*\*([^*]+)\*\*|\[([^\]]+)\]\(([^)]+)\)/g;

  function appendInline(parent, text) {
    let last = 0;
    let match;
    INLINE.lastIndex = 0;
    while ((match = INLINE.exec(text)) !== null) {
      if (match.index > last) {
        parent.appendChild(document.createTextNode(text.slice(last, match.index)));
      }
      if (match[1] !== undefined) {
        const code = document.createElement('code');
        code.className = 'inline';
        code.textContent = match[1];
        parent.appendChild(code);
      } else if (match[2] !== undefined) {
        const strong = document.createElement('strong');
        strong.textContent = match[2];
        parent.appendChild(strong);
      } else {
        const link = document.createElement('a');
        link.textContent = match[3];
        const href = match[4];
        if (/^(https?:|mailto:)/.test(href)) {
          link.href = href;
          if (/^https?:/.test(href)) {
            link.target = '_blank';
            link.rel = 'noopener';
          }
        } else {
          link.href = `https://github.com/cruciblerust/crucible/blob/main/${href.replace(/^\.\//, '')}`;
          link.target = '_blank';
          link.rel = 'noopener';
        }
        parent.appendChild(link);
      }
      last = match.index + match[0].length;
    }
    if (last < text.length) {
      parent.appendChild(document.createTextNode(text.slice(last)));
    }
  }

  function parseChangelog(markdown) {
    const lines = markdown.replace(/\r\n/g, '\n').split('\n');
    const sections = [];
    let current = null;
    let paragraph = [];
    let list = null;
    let currentItem = null;

    function flushParagraph() {
      if (!paragraph.length) return;
      if (current) current.blocks.push({ type: 'paragraph', text: paragraph.join(' ') });
      paragraph = [];
    }

    function flushList() {
      if (list) {
        current.blocks.push({ type: 'list', items: list });
      }
      list = null;
      currentItem = null;
    }

    for (const rawLine of lines) {
      const line = rawLine.replace(/\s+$/, '');
      const heading = line.match(/^##\s+(.*)/);
      if (heading) {
        flushParagraph();
        flushList();
        const n = sections.length + 1;
        current = { id: `section-${n}`, heading: heading[1].trim(), blocks: [] };
        sections.push(current);
        continue;
      }

      if (/^#\s+/.test(line)) continue;

      if (!line) {
        flushParagraph();
        flushList();
        continue;
      }

      if (!current) continue;

      const bullet = line.match(/^[-*]\s+(.*)/);
      if (bullet) {
        flushParagraph();
        if (!list) list = [];
        const item = { text: bullet[1].trim() };
        list.push(item);
        currentItem = item;
        continue;
      }

      const label = line.match(/^([A-Za-z][A-Za-z0-9 -]*):$/);
      if (label && !list) {
        flushParagraph();
        current.blocks.push({ type: 'label', text: label[1] });
        continue;
      }

      if (list && currentItem && /^\s+/.test(rawLine)) {
        currentItem.text += ` ${line.trim()}`;
        continue;
      }

      flushList();
      paragraph.push(line.trim());
    }

    flushParagraph();
    flushList();
    return sections;
  }

  function renderHeading(heading, id) {
    const h2 = document.createElement('h2');
    const parts = heading.split(/\s+—\s+/);
    const version = document.createElement('span');
    version.className = 'changelog-version';
    version.textContent = parts[0];
    h2.appendChild(version);
    if (parts[1]) {
      const date = document.createElement('span');
      date.className = 'changelog-date';
      date.textContent = parts.slice(1).join(' — ');
      h2.appendChild(date);
    }
    h2.id = `${id}-title`;
    return h2;
  }

  function renderChangelog(sections) {
    container.replaceChildren();
    if (!sections.length) {
      const empty = document.createElement('p');
      empty.className = 'changelog-status';
      empty.textContent = 'No releases are recorded yet.';
      container.appendChild(empty);
      return;
    }

    for (const section of sections) {
      const entry = document.createElement('section');
      entry.className = 'changelog-entry';
      entry.id = section.id;
      entry.setAttribute('aria-labelledby', `${section.id}-title`);
      entry.appendChild(renderHeading(section.heading, section.id));

      for (const block of section.blocks) {
        if (block.type === 'label') {
          const label = document.createElement('h3');
          label.className = 'changelog-label';
          label.textContent = block.text;
          entry.appendChild(label);
        } else if (block.type === 'paragraph') {
          const p = document.createElement('p');
          appendInline(p, block.text);
          entry.appendChild(p);
        } else if (block.type === 'list') {
          const ul = document.createElement('ul');
          ul.className = 'changelog-entry-list';
          for (const item of block.items) {
            const li = document.createElement('li');
            appendInline(li, item.text);
            ul.appendChild(li);
          }
          entry.appendChild(ul);
        }
      }
      container.appendChild(entry);
    }

    if (location.hash) {
      const target = document.getElementById(location.hash.slice(1));
      if (target) target.scrollIntoView({ block: 'start' });
    }
  }

  (async () => {
    try {
      const res = await fetch(SOURCE, { cache: 'no-store' });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const markdown = await res.text();
      renderChangelog(parseChangelog(markdown));
    } catch (err) {
      container.replaceChildren();
      const failed = document.createElement('p');
      failed.className = 'changelog-status changelog-status--error';
      failed.textContent = `Could not load the changelog (${err.message}). Read RELEASE.md on GitHub instead.`;
      const link = document.createElement('a');
      link.href = 'https://github.com/cruciblerust/crucible/blob/main/RELEASE.md';
      link.textContent = 'Open RELEASE.md';
      failed.appendChild(document.createTextNode(' '));
      failed.appendChild(link);
      container.appendChild(failed);
    }
  })();
})();
