import { useEffect, useState } from 'react';

/** The secret after the `#` of a link, which browsers do not send to the server. */
export function useLinkSecret(): string {
  const [secret, setSecret] = useState(() => window.location.hash.slice(1));
  useEffect(() => {
    function read() {
      if (!window.location.hash) return;
      setSecret(window.location.hash.slice(1));
      // Out of the address bar, so that it is not shown, shared or saved as a bookmark.
      window.history.replaceState(null, '', window.location.pathname);
    }
    read();
    // Someone can also paste another link while this page is open.
    window.addEventListener('hashchange', read);
    return () => window.removeEventListener('hashchange', read);
  }, []);
  return secret;
}
