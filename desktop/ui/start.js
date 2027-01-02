const { invoke } = window.__TAURI__.core;
const address = document.getElementById('address');
const error = document.getElementById('error');

document.querySelector('form').addEventListener('submit', (event) => {
  event.preventDefault();
  error.textContent = '';
  invoke('open_server', { address: address.value }).catch((message) => {
    error.textContent = message;
  });
});

const hosted = document.getElementById('hosted');

// Offered only to someone who removed it.
invoke('list_servers').then(({ all }) => {
  hosted.hidden = all.some(({ address }) => address === 'https://app.poldersuite.com/');
});

hosted.addEventListener('click', () => {
  address.value = 'app.poldersuite.com';
  document.querySelector('form').requestSubmit();
});
