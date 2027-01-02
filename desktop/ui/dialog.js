const { invoke } = window.__TAURI__.core;
const name = document.getElementById('name');
const label = document.querySelector('label');
const confirmButton = document.getElementById('confirm');
const cancel = document.getElementById('cancel');
const error = document.getElementById('error');

let asked = null;

const close = () => invoke('close_dialog');

// Called by the app, just before it shows this page.
async function ask(action, address) {
  asked = null;
  error.textContent = '';
  const { all } = await invoke('list_servers');
  const server = all.find((one) => one.address === address);
  if (!server) return close();
  const renaming = action === 'rename';
  const host = new URL(address).host;
  document.getElementById('heading').textContent = renaming ? 'Rename server' : `Remove ${server.label}?`;
  document.getElementById('text').textContent = renaming
    ? `${host}. The name is only for you, on this computer. Leave it empty to use the name of the organisation.`
    : `${host} leaves this list, with the name you gave it. Nothing on the server is deleted, and you can add it again.`;
  name.hidden = !renaming;
  label.hidden = !renaming;
  name.value = server.name ?? '';
  name.placeholder = server.organisation ?? host;
  confirmButton.textContent = renaming ? 'Save' : 'Remove';
  confirmButton.className = renaming ? 'primary' : 'danger';
  asked = { action, address };
  // So that Enter does not remove anything by accident.
  requestAnimationFrame(() => (renaming ? name : cancel).focus());
}

document.querySelector('form').addEventListener('submit', (event) => {
  event.preventDefault();
  if (!asked) return;
  const { action, address } = asked;
  const done =
    action === 'rename'
      ? invoke('rename_server', { address, name: name.value })
      : invoke('remove_server', { address });
  done.then(close).catch((message) => {
    error.textContent = message;
  });
});

cancel.addEventListener('click', close);
document.addEventListener('keydown', (event) => {
  if (event.key === 'Escape') close();
});
