const { invoke } = window.__TAURI__.core;
const address = document.getElementById('address');
const error = document.getElementById('error');

invoke('saved_server').then((saved) => {
  address.value = saved ?? '';
});

document.querySelector('form').addEventListener('submit', (event) => {
  event.preventDefault();
  error.textContent = '';
  invoke('open_server', { address: address.value }).catch((message) => {
    error.textContent = message;
  });
});
