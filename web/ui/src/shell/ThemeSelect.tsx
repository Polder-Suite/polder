import { useContext } from 'react';
import { api } from '../api';
import { Select } from '../components/Select';
import { SessionContext } from '../session';
import { pickTheme, useTheme, type Theme } from '../theme';

export function ThemeSelect() {
  const theme = useTheme();
  // Before someone signs in there is no profile to keep it in.
  const signedIn = useContext(SessionContext) !== null;

  function choose(next: Theme) {
    pickTheme(next);
    // Failing is harmless: this browser keeps the choice.
    if (signedIn) api.put('/v1/session/theme', { theme: next }).catch(() => {});
  }

  return (
    <Select
      label="Theme"
      value={theme}
      onChange={(event) => choose(event.target.value as Theme)}
      options={[
        { value: 'system', label: 'Same as your system' },
        { value: 'light', label: 'Light' },
        { value: 'dark', label: 'Dark' },
      ]}
    />
  );
}
