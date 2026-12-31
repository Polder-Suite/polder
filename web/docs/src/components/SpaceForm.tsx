import { useState, type FormEvent } from 'react';
import { api, ErrorState, KEY_PATTERN, suggestKey, TextArea, TextField } from '@polder/ui';
import { spacePath, type Space } from '../data';
import { Actions } from '../parts';

export function SpaceForm({ spaces, onCancel, onSaved }: {
  spaces: Space[];
  onCancel: () => void;
  onSaved: (key: string) => void;
}) {
  const [name, setName] = useState('');
  const [typedKey, setKey] = useState<string>();
  const [description, setDescription] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const key = typedKey ?? suggestKey(name);
  // Saving under a key that exists would change that space.
  const taken = spaces.some((space) => space.key === key);

  async function save(event: FormEvent) {
    event.preventDefault();
    if (taken) return;
    setBusy(true);
    setError(undefined);
    try {
      await api.put(spacePath(key), { name: name.trim(), description: description.trim() || null });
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
      <TextField
        label="Key"
        hint="Used in addresses and by scripts, such as payments. It cannot be changed after saving."
        error={taken ? 'A space already has this key. Choose another one.' : undefined}
        value={key}
        onChange={(event) => setKey(event.target.value.toLowerCase())}
        pattern={KEY_PATTERN}
        title="Lowercase letters, digits, hyphens and underscores"
        maxLength={64}
        required
      />
      <TextArea
        label="Description"
        hint="Optional. What belongs in this space."
        value={description}
        onChange={(event) => setDescription(event.target.value)}
        maxLength={1000}
      />
      <Actions busy={busy} label="Make space" onCancel={onCancel} />
    </form>
  );
}
