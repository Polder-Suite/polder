import { Select } from '../components/fields';
import { useTheme, type Theme } from '../theme';

export function ThemeSelect() {
  const [theme, setTheme] = useTheme();
  return (
    <Select
      label="Theme"
      value={theme}
      onChange={(event) => setTheme(event.target.value as Theme)}
      options={[
        { value: 'system', label: 'Same as your system' },
        { value: 'light', label: 'Light' },
        { value: 'dark', label: 'Dark' },
      ]}
    />
  );
}
