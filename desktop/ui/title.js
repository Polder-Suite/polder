const { invoke } = window.__TAURI__.core;
const appWindow = window.__TAURI__.window.getCurrentWindow();

// Called by the app too, after the open server changed.
async function draw() {
  const { all, current } = await invoke('list_servers');
  const open = all.find(({ address }) => address === current);
  document.getElementById('server').textContent = open ? open.label : '';
}

document.getElementById('minimize').addEventListener('click', () => appWindow.minimize());
document.getElementById('maximize').addEventListener('click', () => appWindow.toggleMaximize());
document.getElementById('close').addEventListener('click', () => appWindow.close());
draw();
