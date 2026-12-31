/** Which project a page shows, and the button to make an item. */
import { useEffect, useState, type ReactNode } from 'react';
import { api, Button, Dialog, EmptyState, Loaded, navigate, PageHeader, usePath, useSearch, useSession, useSharedData, useOpenedWorkspace, useWorkspaces, ReadOnly } from '@polder/ui';
import { CreateItemDialog } from './components/CreateItemDialog';
import { ProjectForm } from './components/ProjectForm';
import type { Project } from './data';

const STORED = 'polder-work.project';

export function remembered(): string | null {
  try {
    return localStorage.getItem(STORED);
  } catch {
    return null;
  }
}

export function remember(key: string) {
  try {
    localStorage.setItem(STORED, key);
  } catch {
    // Without storage the choice lasts until the page is left.
  }
}

export function useProjects() {
  const allowed = useSession().can('projects:read');
  return useSharedData(
    allowed ? '/v1/projects' : null,
    (signal) => api.all<Project>('/v1/projects?limit=200', { signal }),
    { pollMs: 30_000 },
  );
}

function Bar({ projects, current }: { projects: Project[]; current: Project }) {
  const allowed = useSession().can('items:write');
  const [open, setOpen] = useState(false);
  if (!allowed) return null;
  return (
    <div className="wk-bar">
      <Button icon="plus" onClick={() => setOpen(true)}>
        Create
      </Button>
      {open && <CreateItemDialog projects={projects} current={current.key} onClose={() => setOpen(false)} />}
    </div>
  );
}

/** The projects of the workspace you are in. */
export function useShownProjects(projects: Project[] | undefined) {
  const { current } = useWorkspaces();
  return (projects ?? []).filter((project) => current === null || project.workspace === current);
}

/**
 * Loads the projects and picks one: the one asked for, the one in the address,
 * the last one used, or the first. The last two are of the workspace you are in.
 */
function Projects({ asked, required, bar: withBar = true, children }: {
  asked?: string;
  /** The page cannot be shown without a project. */
  required: boolean;
  /** Leave out where no item is made. */
  bar?: boolean;
  children: (project: Project | undefined, projects: Project[]) => ReactNode;
}) {
  const { can } = useSession();
  const projects = useProjects();
  const inAddress = useSearch().get('project');
  const path = usePath();
  const list = projects.data;
  const shown = useShownProjects(list);
  const { canMake } = useWorkspaces();
  const named = list?.find((project) => project.key === (asked ?? inAddress));
  const current = named ?? shown.find((project) => project.key === remembered()) ?? shown[0];
  // A link to a project leads into its workspace. An item page does that itself.
  const linked = asked === undefined ? named : undefined;
  useOpenedWorkspace(linked?.key ?? '', linked?.workspace);
  // New items go into a project here, and not in an archived or read-only workspace.
  const open = canMake ? shown : [];

  useEffect(() => {
    if (current) remember(current.key);
  }, [current?.key]);

  async function saved(key: string) {
    remember(key);
    await projects.refetch();
    navigate(`${path}?project=${encodeURIComponent(key)}`);
  }

  const into = open.find((project) => project.key === current?.key) ?? open[0];
  const bar = withBar && into && <Bar projects={open} current={into} />;
  if (!required) {
    return (
      <>
        {bar}
        {children(current, list ?? [])}
      </>
    );
  }
  if (!can('projects:read')) {
    return <EmptyState title="You cannot see projects">Ask an admin of your organisation.</EmptyState>;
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
          <FirstProject projects={list!} onSaved={(key) => void saved(key)} />
        )
      }
    </Loaded>
  );
}

function FirstProject({ projects, onSaved }: {
  /** Those of other workspaces, whose keys are taken. */
  projects: Project[];
  onSaved: (key: string) => void;
}) {
  const { many, canMake } = useWorkspaces();
  const allowed = useSession().can('projects:write') && canMake;
  const [open, setOpen] = useState(false);
  return (
    <>
      <PageHeader title="Start with a project">
        A project holds your tasks, bugs and stories, with its own board.
      </PageHeader>
      <EmptyState
        title={many ? 'This workspace has no projects yet' : 'There are no projects yet'}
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
      <ReadOnly />
      <Dialog open={open} title="Make a project" onClose={() => setOpen(false)}>
        <ProjectForm projects={projects} onCancel={() => setOpen(false)} onSaved={onSaved} />
      </Dialog>
    </>
  );
}

export function ProjectFrame({ bar, children }: { bar?: boolean; children: (project: Project) => ReactNode }) {
  return <Projects required bar={bar}>{(project) => children(project!)}</Projects>;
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
