/** The bar above every page: which project, and the button to make an item. */
import { useEffect, useState, type ReactNode } from 'react';
import { api, Button, Dialog, EmptyState, Loaded, navigate, PageHeader, Select, useData, usePath, useSearch, useSession } from '@polder/ui';
import { CreateItemDialog } from './components/CreateItemDialog';
import { ProjectForm } from './components/ProjectForm';
import { useOnChange, type Project } from './data';

const STORED = 'polder-work.project';

function remembered(): string | null {
  try {
    return localStorage.getItem(STORED);
  } catch {
    return null;
  }
}

function remember(key: string) {
  try {
    localStorage.setItem(STORED, key);
  } catch {
    // Without storage the choice lasts until the page is left.
  }
}

export function useProjects() {
  const allowed = useSession().can('projects:read');
  const projects = useData(
    allowed ? '/v1/projects' : null,
    (signal) => api.all<Project>('/v1/projects?limit=200', { signal }),
    { pollMs: 30_000 },
  );
  useOnChange(() => void projects.refetch());
  return projects;
}

interface BarProps {
  projects: Project[];
  current: Project;
  onSaved: (key: string) => void;
}

function Bar({ projects, current, onSaved }: BarProps) {
  const { can } = useSession();
  const path = usePath();
  const [dialog, setDialog] = useState<'item' | 'project' | null>(null);

  function choose(key: string) {
    remember(key);
    // An item belongs to its project, so from there you go to the board.
    navigate(`${path.startsWith('/items/') ? '/' : path}?project=${encodeURIComponent(key)}`);
  }

  return (
    <div className="wk-bar">
      <div className="wk-bar__project">
        <Select
          label="Project"
          value={current.key}
          onChange={(event) => choose(event.target.value)}
          options={projects.map((project) => ({ value: project.key, label: `${project.name} (${project.key})` }))}
        />
      </div>
      {can('projects:write') && (
        <Button variant="quiet" onClick={() => setDialog('project')}>
          New project
        </Button>
      )}
      {can('items:write') && (
        <Button icon="plus" className="wk-bar__create" onClick={() => setDialog('item')}>
          Create
        </Button>
      )}
      <Dialog open={dialog === 'project'} title="New project" onClose={() => setDialog(null)}>
        <ProjectForm
          projects={projects}
          onCancel={() => setDialog(null)}
          onSaved={(key) => {
            setDialog(null);
            onSaved(key);
          }}
        />
      </Dialog>
      {dialog === 'item' && (
        <CreateItemDialog projects={projects} current={current.key} onClose={() => setDialog(null)} />
      )}
    </div>
  );
}

/**
 * Loads the projects and picks one: the one asked for, the one in the address,
 * the last one used, or the first.
 */
function Projects({ asked, required, children }: {
  asked?: string;
  /** The page cannot be shown without a project. */
  required: boolean;
  children: (project: Project | undefined, projects: Project[]) => ReactNode;
}) {
  const { can } = useSession();
  const projects = useProjects();
  const inAddress = useSearch().get('project');
  const path = usePath();
  const list = projects.data;
  const wanted = asked ?? inAddress ?? remembered();
  const current = list?.find((project) => project.key === wanted) ?? list?.[0];

  useEffect(() => {
    if (current) remember(current.key);
  }, [current?.key]);

  async function saved(key: string) {
    remember(key);
    await projects.refetch();
    navigate(`${path}?project=${encodeURIComponent(key)}`);
  }

  const bar = current && <Bar projects={list!} current={current} onSaved={(key) => void saved(key)} />;
  if (!required) {
    return (
      <>
        {bar}
        {children(current, list ?? [])}
      </>
    );
  }
  if (!can('projects:read')) {
    return <EmptyState title="You cannot see projects">Ask someone who manages accounts for access.</EmptyState>;
  }
  return (
    <Loaded data={projects}>
      {() =>
        current ? (
          <>
            {bar}
            <div className="pl-stack" key={current.key}>
              {children(current, list!)}
            </div>
          </>
        ) : (
          <FirstProject onSaved={(key) => void saved(key)} />
        )
      }
    </Loaded>
  );
}

function FirstProject({ onSaved }: { onSaved: (key: string) => void }) {
  const allowed = useSession().can('projects:write');
  const [open, setOpen] = useState(false);
  return (
    <>
      <PageHeader title="Start with a project">
        A project holds your tasks, bugs and stories, with its own board.
      </PageHeader>
      <EmptyState
        title="There are no projects yet"
        action={
          allowed && (
            <Button size="large" onClick={() => setOpen(true)}>
              Make a project
            </Button>
          )
        }
      >
        {allowed ? 'It gets the columns To do, In progress, In review and Done. You can change them later.' : 'Ask someone who can manage projects to make one.'}
      </EmptyState>
      <Dialog open={open} title="Make a project" onClose={() => setOpen(false)}>
        <ProjectForm projects={[]} onCancel={() => setOpen(false)} onSaved={onSaved} />
      </Dialog>
    </>
  );
}

export function ProjectFrame({ children }: { children: (project: Project) => ReactNode }) {
  return <Projects required>{(project) => children(project!)}</Projects>;
}

/** For pages that also work without a project. */
export function AnyFrame({ asked, children }: {
  asked?: string;
  children: ReactNode | ((project: Project | undefined) => ReactNode);
}) {
  return (
    <Projects asked={asked} required={false}>
      {(project) => (typeof children === 'function' ? children(project) : children)}
    </Projects>
  );
}
