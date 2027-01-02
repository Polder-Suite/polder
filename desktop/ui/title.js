const { invoke } = window.__TAURI__.core;
const appWindow = window.__TAURI__.window.getCurrentWindow();

// Called by the app too, after the open server changed.
async function draw() {
  const { current } = await invoke('list_servers');
  document.getElementById('server').textContent = current ? new URL(current).host : '';
}

document.getElementById('minimize').addEventListener('click', () => appWindow.minimize());
document.getElementById('maximize').addEventListener('click', () => appWindow.toggleMaximize());
document.getElementById('close').addEventListener('click', () => appWindow.close());
draw();
