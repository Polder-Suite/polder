import { useState } from 'react';
import { api, Button, Dialog, EmptyState, ErrorState, Loaded, PageHeader, StatusTag, useSession, ReadOnly, useWorkspaces } from '@polder/ui';
import { CompleteCycle } from '../components/CompleteCycle';
import { CycleForm } from '../components/CycleForm';
import { etagOf, formatDay, projectPath, useCycles, type Cycle, type Project } from '../data';

const STATES = {
  active: { tone: 'progress', word: 'Active' },
  planned: { tone: 'neutral', word: 'Planned' },
  completed: { tone: 'success', word: 'Completed' },
} as const;

export function CyclesPage({ project }: { project: Project }) {
  const { canChange, canMake } = useWorkspaces();
  const canWrite = useSession().can('projects:write') && canChange(project.workspace);
  const cycles = useCycles(project.key);
  // `null` is closed and `'new'` makes one.
  const [editing, setEditing] = useState<string | null>(null);
  const [completing, setCompleting] = useState<string | null>(null);
  const [error, setError] = useState<unknown>();
  const [busy, setBusy] = useState<string>();
  const all = cycles.data ?? [];
  const active = all.find((cycle) => cycle.state === 'active');
  const edited = all.find((cycle) => cycle.id === editing);
  const ending = all.find((cycle) => cycle.id === completing);
  // Nothing new in an archived workspace.
  const add = canWrite && canMake && (
    <Button icon="plus" variant="secondary" onClick={() => setEditing('new')}>
      New cycle
    </Button>
  );

  async function start(cycle: Cycle) {
    setBusy(cycle.id);
    setError(undefined);
    try {
      await api.post(`${projectPath(project.key)}/cycles/${encodeURIComponent(cycle.id)}/start`, undefined, {
        ifMatch: etagOf(cycle.version),
      });
    } catch (caught) {
      setError(caught);
    }
    await cycles.refetch();
    setBusy(undefined);
  }

  return (
    <>
      <PageHeader title="Cycles" actions={add}>
        A cycle is a planned stretch of work. One can be active at a time.
      </PageHeader>
      <ReadOnly workspace={project.workspace} />
      {error !== undefined && <ErrorState error={error} />}
      <Loaded data={cycles}>
        {(items) =>
          items.length === 0 ? (
            <EmptyState title="There are no cycles yet">
              The board shows every item until a cycle is active.
            </EmptyState>
          ) : (
            <ul className="wk-cycles">
              {items.map((cycle) => (
                <li key={cycle.id} aria-labelledby={cycle.id}>
                  <div className="wk-cycles__main">
                    <div className="pl-row">
                      <h2 id={cycle.id} className="subheading">
                        {cycle.name}
                      </h2>
                      <StatusTag tone={STATES[cycle.state].tone}>{STATES[cycle.state].word}</StatusTag>
                    </div>
                    <p className="pl-muted">
                      {formatDay(cycle.starts_on)} to {formatDay(cycle.ends_on)}
                    </p>
                    {cycle.goal && <p className="wk-text">{cycle.goal}</p>}
                  </div>
                  {canWrite && cycle.state !== 'completed' && (
                    <div className="pl-row">
                      <Button variant="quiet" onClick={() => setEditing(cycle.id)}>
                        Change<span className="pl-hidden"> {cycle.name}</span>
                      </Button>
                      {cycle.state === 'planned' ? (
                        <Button
                          variant="secondary"
                          busy={busy === cycle.id}
                          disabled={Boolean(active)}
                          title={active ? `Complete ${active.name} first` : undefined}
                          onClick={() => void start(cycle)}
                        >
                          Start<span className="pl-hidden"> {cycle.name}</span>
                        </Button>
                      ) : (
                        <Button onClick={() => setCompleting(cycle.id)}>
                          Complete<span className="pl-hidden"> {cycle.name}</span>
                        </Button>
                      )}
                    </div>
                  )}
                </li>
              ))}
            </ul>
          )
        }
      </Loaded>
      {canWrite && active && all.some((cycle) => cycle.state === 'planned') && (
        <p className="pl-muted">To start another cycle, complete {active.name} first.</p>
      )}
      <Dialog
        open={editing === 'new' || edited !== undefined}
        title={editing === 'new' ? 'New cycle' : 'Change cycle'}
        onClose={() => setEditing(null)}
      >
        <CycleForm
          project={project.key}
          cycle={edited}
          onReload={cycles.refetch}
          onCancel={() => setEditing(null)}
          onSaved={() => {
            setEditing(null);
            void cycles.refetch();
          }}
        />
      </Dialog>
      {ending && (
        <CompleteCycle
          cycle={ending}
          cycles={all}
          onClose={() => setCompleting(null)}
          onChanged={() => void cycles.refetch()}
        />
      )}
    </>
  );
}
