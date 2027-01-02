const { invoke } = window.__TAURI__.core;

function button(text, label, onClick) {
  const element = document.createElement('button');
  element.textContent = text;
  element.title = label;
  element.setAttribute('aria-label', label);
  element.addEventListener('click', onClick);
  return element;
}

// Called by the app too, after the list or the open server changed.
async function draw() {
  const { all, current } = await invoke('list_servers');
  const items = all.map(({ address, label, initials }) => {
    const host = new URL(address).host;
    const title = label === host ? host : `${label} (${host})`;
    const open = button(initials, title, () => invoke('open_server', { address }));
    open.setAttribute('aria-current', String(address === current));
    const rename = button('✎', `Rename ${label}`, () => invoke('open_dialog', { action: 'rename', address }));
    rename.className = 'rename';
    const remove = button('×', `Remove ${label}`, () => invoke('open_dialog', { action: 'remove', address }));
    remove.className = 'remove';
    const item = document.createElement('li');
    item.append(open, rename, remove);
    return item;
  });
  document.getElementById('servers').replaceChildren(...items);
}

document.getElementById('add').addEventListener('click', () => invoke('add_server'));
draw();
