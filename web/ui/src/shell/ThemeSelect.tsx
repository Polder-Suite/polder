import { useContext, useSyncExternalStore } from 'react';
import { api } from '../api';
import { Icon } from '../components/Icon';
import { SessionContext } from '../session';
import { pickTheme, useTheme, type Theme } from '../theme';

const DARK_SYSTEM = '(prefers-color-scheme: dark)';

function subscribeToSystem(listener: () => void) {
  const query = window.matchMedia?.(DARK_SYSTEM);
  query?.addEventListener('change', listener);
  return () => query?.removeEventListener('change', listener);
}

const systemIsDark = () => window.matchMedia?.(DARK_SYSTEM).matches ?? false;

const CHOICES = [
  { value: 'light', label: 'Light', icon: 'sun' },
  { value: 'dark', label: 'Dark', icon: 'moon' },
] as const;

export function ThemeSelect() {
  const theme = useTheme();
  const dark = useSyncExternalStore(subscribeToSystem, systemIsDark);
  // Until someone chooses, the screens follow the system, so show what that gives.
  const shown = theme === 'system' ? (dark ? 'dark' : 'light') : theme;
  // Before someone signs in there is no profile to keep it in.
  const signedIn = useContext(SessionContext) !== null;

  function choose(next: Theme) {
    pickTheme(next);
    // Failing is harmless: this browser keeps the choice.
    if (signedIn) api.put('/v1/session/theme', { theme: next }).catch(() => {});
  }

  return (
    <div className="pl-theme" role="group" aria-label="Theme">
      {CHOICES.map(({ value, label, icon }) => (
        <button
          key={value}
          type="button"
          aria-label={label}
          title={label}
          aria-pressed={shown === value}
          onClick={() => choose(value)}
        >
          <Icon name={icon} size={18} />
        </button>
      ))}
    </div>
  );
}
