import { useState, type FormEvent } from 'react';
import { api, Banner, Button, Dialog, ErrorState, LinkButton, Select, TextArea, TextField, usePath, useSearch, useSession, useWorkspaceLabel } from '@polder/ui';
import {
  announceChange,
  itemHref,
  PRIORITIES,
  PRIORITY_WORDS,
  serviceList,
  TYPE_WORDS,
  TYPES,
  useAttempt,
  useCycles,
  useNames,
  type ItemType,
  type Priority,
  type Project,
  type Saved,
} from '../data';
import { Actions } from '../parts';

export function CreateItemDialog({ projects, current, onClose }: {
  projects: Project[];
  current: string;
  onClose: () => void;
}) {
  const { people } = useNames();
  const { person: me } = useSession();
  const scope = useSearch().get('scope');
  const onBoard = usePath() === '/' && (scope === null || scope === 'cycle');
  const [project, setProject] = useState(current);
  const [title, setTitle] = useState('');
  const [type, setType] = useState<ItemType>('task');
  const [priority, setPriority] = useState<Priority>('medium');
  const [assignee, setAssignee] = useState('');
  const [description, setDescription] = useState('');
  const [services, setServices] = useState('');
  const [typedCycle, setCycle] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const [made, setMade] = useState<Saved>();
  const cycles = useCycles(project);
  const open = (cycles.data ?? []).filter((cycle) => cycle.state !== 'completed');
  // On the board of the active cycle, a new item belongs there.
  const active = onBoard ? open.find((cycle) => cycle.state === 'active')?.id : undefined;
  const cycle = typedCycle ?? active ?? '';
  const attempt = useAttempt();
  const workspace = useWorkspaceLabel();

  async function save(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    const body = {
      project,
      title: title.trim(),
      type,
      priority,
      assignee: assignee || undefined,
      description: description.trim() ? description : undefined,
      services: serviceList(services).length ? serviceList(services) : undefined,
      cycle: cycle || undefined,
    };
    try {
      const saved = await api.post<Saved>('/v1/items', body, { idempotencyKey: attempt.key(body) });
      attempt.done();
      setMade(saved);
      announceChange();
    } catch (caught) {
      attempt.failed(caught);
      setError(caught);
    }
    setBusy(false);
  }

  function another() {
    setMade(undefined);
    setTitle('');
    setDescription('');
  }

  return (
    <Dialog open title="Create an item" onClose={onClose}>
      {made ? (
        <div className="pl-stack">
          <Banner tone="success" title={`${made.key} is made.`}>
            {made.title}
          </Banner>
          {made.warnings.length > 0 && (
            <div className="wk-note">
              <p>It is saved. You may want to look at this:</p>
              <ul>
                {made.warnings.map((warning) => (
                  <li key={warning}>{warning}</li>
                ))}
              </ul>
            </div>
          )}
          <div className="pl-actions">
            <Button variant="quiet" onClick={another}>
              Create another
            </Button>
            <LinkButton variant="secondary" href={itemHref(made.key)} onClick={onClose}>
              Open {made.key}
            </LinkButton>
            <Button onClick={onClose} autoFocus>
              Done
            </Button>
          </div>
        </div>
      ) : (
        <form className="pl-stack" onSubmit={save}>
          {error !== undefined && <ErrorState error={error} />}
          <TextField
            label="Title"
            value={title}
            onChange={(event) => setTitle(event.target.value)}
            maxLength={200}
            autoFocus
            required
          />
          <Select
            label="In project"
            value={project}
            onChange={(event) => {
              setProject(event.target.value);
              setCycle(undefined);
            }}
            options={projects.map((one) => {
              const where = workspace(one.workspace);
              return { value: one.key, label: where ? `${one.name} (${where})` : one.name };
            })}
          />
          <div className="wk-pair">
            <Select
              label="Type"
              value={type}
              onChange={(event) => setType(event.target.value as ItemType)}
              options={TYPES.map((value) => ({ value, label: TYPE_WORDS[value] }))}
            />
            <Select
              label="Priority"
              value={priority}
              onChange={(event) => setPriority(event.target.value as Priority)}
              options={PRIORITIES.map((value) => ({ value, label: PRIORITY_WORDS[value] }))}
            />
          </div>
          <Select label="Assignee" value={assignee} onChange={(event) => setAssignee(event.target.value)}>
            <option value="">Nobody yet</option>
            <option value={me.key}>Me</option>
            {people
              .filter((person) => person.key !== me.key)
              .map((person) => (
                <option key={person.key} value={person.key}>
                  {person.name}
                </option>
              ))}
          </Select>
          <Select label="Cycle" value={cycle} onChange={(event) => setCycle(event.target.value)}>
            <option value="">Backlog</option>
            {open.map((one) => (
              <option key={one.id} value={one.id}>
                {one.name}
              </option>
            ))}
          </Select>
          <TextArea
            label="Description (optional)"
            hint="Markdown."
            value={description}
            onChange={(event) => setDescription(event.target.value)}
          />
          <TextField
            label="Services (optional)"
            hint="Service keys, separated by commas or spaces."
            value={services}
            onChange={(event) => setServices(event.target.value)}
          />
          <Actions busy={busy} label="Create" onCancel={onClose} />
        </form>
      )}
    </Dialog>
  );
}
