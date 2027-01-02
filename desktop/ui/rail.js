const { invoke } = window.__TAURI__.core;

/** Two letters for a server: of its name, without the usual "app." or "www.". */
function initials(address) {
  const name = new URL(address).hostname.replace(/^(app|www)\./, '');
  return name.slice(0, 2).toUpperCase();
}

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
  const items = all.map((address) => {
    const host = new URL(address).host;
    const open = button(initials(address), host, () => invoke('open_server', { address }));
    open.setAttribute('aria-current', String(address === current));
    const remove = button('×', `Remove ${host}`, () => invoke('remove_server', { address }));
    remove.className = 'remove';
    const item = document.createElement('li');
    item.append(open, remove);
    return item;
  });
  document.getElementById('servers').replaceChildren(...items);
}

document.getElementById('add').addEventListener('click', () => invoke('add_server'));
draw();
