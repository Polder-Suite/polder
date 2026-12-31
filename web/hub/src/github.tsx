/** Signing in with GitHub. Hub asks GitHub; the screens only send people there and back. */
import { useEffect, useState } from 'react';
import { api, ApiError, browser, Button, type ButtonProps, type Redirect } from '@polder/ui';

export const GITHUB_PATH = '/github';
const STORED = 'polder.hub.github';

/** What was started, to try again after coming back. The invitation itself is not kept. */
interface Started {
  return_to: string;
  invited: boolean;
}

export function started(): Started {
  try {
    const found = JSON.parse(window.sessionStorage.getItem(STORED) ?? '') as Started;
    return { return_to: String(found.return_to), invited: found.invited === true };
  } catch {
    return { return_to: '/', invited: false };
  }
}

export function useGitHub(options: { returnTo: string; invitation?: string; onOff: () => void; starting?: boolean }) {
  const [busy, setBusy] = useState(options.starting ?? false);
  const [error, setError] = useState<unknown>();

  // The back button can bring this page back as it was left, with the button still busy.
  useEffect(() => {
    const back = (event: PageTransitionEvent) => event.persisted && setBusy(false);
    window.addEventListener('pageshow', back);
    return () => window.removeEventListener('pageshow', back);
  }, []);

  async function start() {
    setBusy(true);
    setError(undefined);
    const { returnTo: return_to, invitation } = options;
    try {
      window.sessionStorage.setItem(STORED, JSON.stringify({ return_to, invited: invitation !== undefined }));
    } catch {
      // Trying again then starts at the products.
    }
    try {
      browser.go((await api.post<Redirect>('/v1/github/start', { return_to, invitation })).redirect);
    } catch (caught) {
      if (caught instanceof ApiError && caught.code === 'github_off') return options.onOff();
      setError(caught);
      setBusy(false);
    }
  }
  return { busy, error, start };
}

export function GitHubButton({ children = 'Continue with GitHub', ...props }: ButtonProps) {
  return (
    <Button size="large" {...props}>
      <svg width="18" height="18" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
        <path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82a7.4 7.4 0 0 1 4 0c1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8Z" />
      </svg>
      {children}
    </Button>
  );
}
