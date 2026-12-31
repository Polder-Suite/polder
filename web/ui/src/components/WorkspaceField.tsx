/**
 * In which workspace something is. It is only there when there is more than one, so
 * with one workspace a form says nothing about it.
 */
import { useState } from 'react';
import { useWorkspaces } from '../workspaces';
import { Select } from './Select';

/**
 * The value of the field. Without `current` the thing is new: it gets the chosen
 * workspace, and under "All workspaces" the person has to choose one.
 */
export function useWorkspaceValue(current?: string | null) {
  const { many, chosen } = useWorkspaces();
  const [typed, setValue] = useState<string>();
  const value = typed ?? current ?? (current === undefined ? (chosen ?? '') : '');
  // What exists is only moved when the person chose another one.
  const sent = many && value && value !== current ? value : undefined;
  return { value, setValue, missing: many && !value, body: sent === undefined ? {} : { workspace: sent } };
}

export function WorkspaceField({
  value,
  onChange,
  current,
  hint,
  error,
  disabled,
}: {
  value: string;
  onChange: (key: string) => void;
  /** Where the thing is now. An archived one still shows its name. */
  current?: string | null;
  hint?: string;
  error?: string;
  disabled?: boolean;
}) {
  const { many, open, name } = useWorkspaces();
  if (!many) return null;
  const options = open.map((one) => ({ value: one.key, label: one.name, disabled: false }));
  if (current && !open.some((one) => one.key === current)) {
    options.push({ value: current, label: `${name(current)} (archived)`, disabled: true });
  }
  return (
    <Select
      label="Workspace"
      value={value}
      onChange={(event) => onChange(event.target.value)}
      options={options}
      placeholder="Choose a workspace"
      required
      hint={hint}
      error={error}
      disabled={disabled}
    />
  );
}
