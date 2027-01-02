const theme = document.querySelector('#theme');
if (theme) {
  const applyTheme = light => {
    document.body.classList.toggle('light', light);
    theme.setAttribute('aria-pressed', String(light));
    theme.setAttribute('aria-label', light ? 'Switch to dark mode' : 'Switch to light mode');
    theme.textContent = light ? '☾' : '☼';
  };
  let saved = false;
  try {
    saved = localStorage.getItem('stepoff-theme') === 'light';
  } catch {}
  applyTheme(saved);
  theme.hidden = false;
  theme.onclick = () => {
    const light = !document.body.classList.contains('light');
    applyTheme(light);
    try {
      localStorage.setItem('stepoff-theme', light ? 'light' : 'dark');
    } catch {}
  };
}

const osTabs = document.querySelector('.os-tabs');
if (osTabs) {
  const tabButtons = [...osTabs.querySelectorAll('[data-os]')];
  const panels = [...document.querySelectorAll('[data-panel]')];
  const selectOs = os => {
    tabButtons.forEach(btn => {
      btn.setAttribute('aria-pressed', String(btn.dataset.os === os));
    });
    panels.forEach(panel => {
      panel.hidden = panel.dataset.panel !== os;
    });
  };
  tabButtons.forEach(btn => {
    btn.onclick = () => selectOs(btn.dataset.os);
  });
  const isLinux = /Linux/i.test(navigator.userAgent) && !/Android/i.test(navigator.userAgent);
  osTabs.hidden = false;
  selectOs(isLinux ? 'linux' : 'windows');
}

document.querySelectorAll('[data-copy]').forEach(btn => {
  const text = btn.dataset.copy;
  const label = btn.textContent;
  let timer;
  btn.onclick = async () => {
    let copied = false;
    if (navigator.clipboard && navigator.clipboard.writeText) {
      try {
        await navigator.clipboard.writeText(text);
        copied = true;
      } catch {}
    }
    if (!copied) {
      const area = document.createElement('textarea');
      area.value = text;
      area.style.position = 'fixed';
      area.style.opacity = '0';
      document.body.appendChild(area);
      area.select();
      try {
        copied = document.execCommand('copy');
      } catch {}
      area.remove();
    }
    if (copied) {
      btn.textContent = 'Copied';
      clearTimeout(timer);
      timer = setTimeout(() => {
        btn.textContent = label;
      }, 1600);
    }
  };
});

// Multi-page launcher screenshot switcher (zero layout jump)
const tour = document.querySelector('.tour');
const previewLink = document.querySelector('.preview');
const previewImg = document.querySelector('.preview img');
const caption = document.querySelector('.tour-caption');
if (tour && previewLink && previewImg) {
  const buttons = [...tour.querySelectorAll('button[data-src]')];
  const selectTab = activeBtn => {
    buttons.forEach(btn => {
      btn.setAttribute('aria-selected', String(btn === activeBtn));
    });
    previewImg.src = activeBtn.dataset.src;
    previewImg.alt = activeBtn.dataset.alt || '';
    previewLink.href = activeBtn.dataset.src;
    if (caption) caption.textContent = activeBtn.dataset.caption || '';
  };
  buttons.forEach(btn => {
    btn.onclick = () => selectTab(btn);
  });
  // Preload alternate tab screenshots quietly after load so switching is instant.
  addEventListener('load', () => {
    buttons.slice(1).forEach(btn => {
      const img = new Image();
      img.src = btn.dataset.src;
    });
  });
  tour.hidden = false;
}

// Light up the 5 Chinook boot prints one by one when Getting Started enters view.
const trail = document.querySelector('.trail-panel');
if (trail) {
  const lightUp = () => trail.classList.add('is-lit');
  if ('IntersectionObserver' in window) {
    const observer = new IntersectionObserver(
      entries => {
        if (entries.some(e => e.isIntersecting)) {
          lightUp();
          observer.disconnect();
        }
      },
      { threshold: 0.2 }
    );
    observer.observe(trail);
  } else {
    lightUp();
  }
}

// Interactive Stepoff Look & Feel palette swatches
const picker = document.querySelector('.palette-picker');
if (picker) {
  const swatches = [...picker.querySelectorAll('[data-palette]')];
  const applyPalette = name => {
    const valid = swatches.some(s => s.dataset.palette === name) ? name : 'amber';
    if (valid === 'amber') {
      document.body.removeAttribute('data-palette');
    } else {
      document.body.dataset.palette = valid;
    }
    swatches.forEach(s => {
      s.setAttribute('aria-pressed', String(s.dataset.palette === valid));
    });
  };
  let savedPalette = 'amber';
  try {
    savedPalette = localStorage.getItem('stepoff-palette') || 'amber';
  } catch {}
  applyPalette(savedPalette);
  swatches.forEach(s => {
    s.onclick = () => {
      applyPalette(s.dataset.palette);
      try {
        localStorage.setItem('stepoff-palette', s.dataset.palette);
      } catch {}
    };
  });
  picker.hidden = false;
}
