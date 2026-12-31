import { useState, type FormEvent } from 'react';
import { api, ErrorState, TextField, useWorkspaceValue, WorkspaceField } from '@polder/ui';
import { projectPath, type Project } from '../data';
import { Actions } from '../parts';

/** `Payments` gives `PAY`, and `Web shop team` gives `WST`. */
export function suggestProjectKey(name: string): string {
  const words = name
    .normalize('NFKD')
    .replace(/\p{M}/gu, '')
    .toUpperCase()
    .split(/[^A-Z0-9]+/)
    .filter(Boolean);
  const letters = words.length > 1 ? words.map((word) => word[0]).join('') : (words[0] ?? '').slice(0, 3);
  return letters.replace(/^[0-9]+/, '').slice(0, 10);
}

export function ProjectForm({ projects, onCancel, onSaved }: {
  projects: Project[];
  onCancel: () => void;
  onSaved: (key: string) => void;
}) {
  const [name, setName] = useState('');
  const [typedKey, setKey] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const key = typedKey ?? suggestProjectKey(name);
  // Saving under a key that exists would change that project.
  const taken = projects.some((project) => project.key === key);
  const where = useWorkspaceValue();

  async function save(event: FormEvent) {
    event.preventDefault();
    if (taken || where.missing) return;
    setBusy(true);
    setError(undefined);
    try {
      await api.put(projectPath(key), { name: name.trim(), ...where.body });
      onSaved(key);
    } catch (caught) {
      setError(caught);
      setBusy(false);
    }
  }

  return (
    <form className="pl-stack" onSubmit={save}>
      {error !== undefined && <ErrorState error={error} />}
      <TextField label="Name" value={name} onChange={(event) => setName(event.target.value)} maxLength={100} required />
      <WorkspaceField value={where.value} onChange={where.setValue} />
      <TextField
        label="Key"
        hint="Item keys start with it, such as PAY-1. It cannot be changed after saving."
        error={taken ? 'A project already has this key. Choose another one.' : undefined}
        value={key}
        onChange={(event) => setKey(event.target.value.toUpperCase())}
        pattern="[A-Z][A-Z0-9]{1,9}"
        title="2 to 10 capitals and digits, starting with a letter"
        maxLength={10}
        required
      />
      <Actions busy={busy} label="Make project" onCancel={onCancel} />
    </form>
  );
}
