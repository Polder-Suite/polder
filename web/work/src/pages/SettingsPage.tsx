import { useState, type FormEvent } from 'react';
import {
  api,
  ApiError,
  Banner,
  Button,
  ErrorState,
  navigate,
  PageHeader,
  Select,
  TextField,
  useData,
  useSession,
  useWorkspaces,
  WorkspaceField,
} from '@polder/ui';
import type { Board } from '../board';
import { useProjects, useShownProjects } from '../Frame';
import { etagOf, GROUP_WORDS, isConflict, projectPath, type Group, type Project } from '../data';

interface Row {
  /** Only statuses that are saved have an id. */
  id?: string;
  /** Stays the same while the list is changed. */
  row: string;
  name: string;
  group: Group;
}

interface Form {
  name: string;
  workspace: string;
  statuses: Row[];
}

const formOf = (project: Project): Form => ({
  name: project.name,
  workspace: project.workspace,
  statuses: project.statuses.map((status) => ({ ...status, row: status.id })),
});

export function SettingsPage({ project: first }: { project: Project }) {
  const canWrite = useSession().can('projects:write');
  const canCount = useSession().can('items:read');
  const projects = useProjects();
  const here = useShownProjects(projects.data);
  const { many, name: workspaceName } = useWorkspaces();
  const [saved, setSaved] = useState<Project>();
  // The newest we know of.
  const project = [first, projects.data?.find((one) => one.key === first.key), saved]
    .filter((one): one is Project => one !== undefined)
    .reduce((newest, one) => (one.version > newest.version ? one : newest));
  const countPath = `${projectPath(project.key)}/board?limit=1`;
  const counts = useData(canCount ? countPath : null, (signal) => api.get<Board>(countPath, { signal }), {
    pollMs: 30_000,
  });
  const itemsIn = (id: string | undefined) => counts.data?.columns.find((column) => column.id === id)?.total ?? 0;

  /** What is being changed, and the version it was started from. */
  const [draft, setDraft] = useState<{ form: Form; base: Project }>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const [done, setDone] = useState(false);
  const [added, setAdded] = useState(0);
  const form = draft?.form ?? formOf(project);
  const outdated = draft !== undefined && draft.base.version < project.version;

  function change(next: Form) {
    setDone(false);
    setDraft((old) => ({ form: next, base: old?.base ?? project }));
  }
  const changeRow = (row: string, part: Partial<Row>) =>
    change({ ...form, statuses: form.statuses.map((one) => (one.row === row ? { ...one, ...part } : one)) });

  function shift(index: number, step: number) {
    const statuses = [...form.statuses];
    const [moved] = statuses.splice(index, 1);
    statuses.splice(index + step, 0, moved!);
    change({ ...form, statuses });
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    if (!draft || outdated) return;
    setBusy(true);
    setError(undefined);
    const body = {
      name: form.name.trim(),
      // Left out keeps it where it is.
      ...(form.workspace === draft.base.workspace ? {} : { workspace: form.workspace }),
      statuses: form.statuses.map(({ id, name, group }) => ({ id, name: name.trim(), group })),
    };
    // Keeps showing this project when it moves to another workspace.
    if (body.workspace) navigate(`/settings?project=${encodeURIComponent(project.key)}`, { replace: true });
    try {
      const answer = await api.put<Project>(projectPath(project.key), body, { ifMatch: etagOf(draft.base.version) });
      setSaved(answer);
      setDraft(undefined);
      setDone(true);
      void counts.refetch();
    } catch (caught) {
      setError(caught);
      if (isConflict(caught)) await projects.refetch();
      if (caught instanceof ApiError && caught.code === 'status_in_use') void counts.refetch();
    }
    setBusy(false);
  }

  function discard() {
    setDraft(undefined);
    setError(undefined);
  }

  return (
    <>
      <PageHeader title="Project settings">
        The key <span className="pl-key">{project.key}</span> cannot be changed.
        {!canWrite && ' You can look, but not change these.'}
      </PageHeader>
      <div className="wk-choose">
        <Select
          label="Project"
          value={project.key}
          onChange={(event) => navigate(`/settings?project=${encodeURIComponent(event.target.value)}`)}
          options={(here.some((one) => one.key === project.key) ? here : [...here, project]).map((one) => ({
            value: one.key,
            label: `${one.name} (${one.key})`,
          }))}
        />
      </div>
      <form className="pl-stack wk-settings" onSubmit={save}>
        {done && <Banner tone="success">Saved.</Banner>}
        {outdated ? (
          <Banner tone="warning" title="Someone else changed these settings.">
            <p>
              Now saved: {project.name}
              {many && ` in ${workspaceName(project.workspace)}`}, with {project.statuses.map((status) => status.name).join(', ')}. Your changes are
              still below.
            </p>
            <div className="pl-row">
              <Button variant="secondary" onClick={discard}>
                Use theirs
              </Button>
              <Button
                variant="secondary"
                onClick={() => {
                  setError(undefined);
                  setDraft({ form, base: project });
                }}
              >
                Keep mine
              </Button>
            </div>
          </Banner>
        ) : isConflict(error) ? (
          <Banner tone="warning" title="Someone else changed these settings.">
            Nothing was saved. Check your changes and save again.
          </Banner>
        ) : error instanceof ApiError && error.code === 'status_in_use' ? (
          <Banner tone="danger" title={`${error.title}.`}>
            Nothing was saved. Move those items to another status on the board first, then remove the status.
          </Banner>
        ) : (
          error !== undefined && <ErrorState error={error} />
        )}
        <TextField
          label="Project name"
          value={form.name}
          onChange={(event) => change({ ...form, name: event.target.value })}
          readOnly={!canWrite}
          maxLength={100}
          required
        />
        <WorkspaceField
          value={form.workspace}
          onChange={(workspace) => change({ ...form, workspace })}
          current={project.workspace}
          hint="Its items and cycles move along."
          disabled={!canWrite}
        />
        <fieldset className="wk-statuses">
          <legend>Statuses, in the order of the board</legend>
          <p className="pl-muted">
            The group tells reports and agents what a status means. Each group needs at least one status.
          </p>
          <ol>
            {form.statuses.map((status, index) => {
              const count = itemsIn(status.id);
              const only = form.statuses.filter((one) => one.group === status.group).length === 1;
              const why =
                count > 0
                  ? `${count === 1 ? '1 item has' : `${count} items have`} this status. Move them on the board first to remove it.`
                  : only
                    ? `The only status in the group ${GROUP_WORDS[status.group]}, so it cannot be removed.`
                    : undefined;
              const label = status.name || `status ${index + 1}`;
              return (
                <li key={status.row}>
                  <div className="wk-statuses__row">
                    <TextField
                      label={`Name of status ${index + 1}`}
                      value={status.name}
                      onChange={(event) => changeRow(status.row, { name: event.target.value })}
                      readOnly={!canWrite}
                      maxLength={50}
                      required
                    />
                    <Select
                      label="Group"
                      value={status.group}
                      disabled={!canWrite}
                      onChange={(event) => changeRow(status.row, { group: event.target.value as Group })}
                      options={(['todo', 'doing', 'done'] as const).map((value) => ({ value, label: GROUP_WORDS[value] }))}
                    />
                    {canWrite && (
                      <div className="wk-statuses__actions">
                        <Button variant="secondary" disabled={index === 0} onClick={() => shift(index, -1)}>
                          Up<span className="pl-hidden"> {label}</span>
                        </Button>
                        <Button
                          variant="secondary"
                          disabled={index === form.statuses.length - 1}
                          onClick={() => shift(index, 1)}
                        >
                          Down<span className="pl-hidden"> {label}</span>
                        </Button>
                        <Button
                          variant="quiet"
                          disabled={why !== undefined}
                          onClick={() =>
                            change({ ...form, statuses: form.statuses.filter((one) => one.row !== status.row) })
                          }
                        >
                          Remove<span className="pl-hidden"> {label}</span>
                        </Button>
                      </div>
                    )}
                  </div>
                  {canWrite && why && <p className="pl-muted wk-statuses__why">{why}</p>}
                </li>
              );
            })}
          </ol>
          {canWrite && (
            <div>
              <Button
                variant="secondary"
                icon="plus"
                disabled={form.statuses.length >= 30}
                onClick={() => {
                  setAdded(added + 1);
                  change({ ...form, statuses: [...form.statuses, { row: `new-${added}`, name: '', group: 'doing' }] });
                }}
              >
                Add status
              </Button>
            </div>
          )}
        </fieldset>
        {canWrite && (
          <div className="pl-row">
            <Button type="submit" busy={busy} disabled={!draft || outdated}>
              Save
            </Button>
            {draft && (
              <Button variant="quiet" onClick={discard}>
                Undo changes
              </Button>
            )}
          </div>
        )}
      </form>
    </>
  );
}
