/** The projects in the menu of Work, with the pages of the one that is open. */
import { useState } from 'react';
import {
  Button,
  Dialog,
  Icon,
  Link,
  MenuSection,
  navigate,
  useFolded,
  usePath,
  useSearch,
  useSession,
  type IconName,
  WorkspaceName,
} from '@polder/ui';
import { ProjectForm } from './components/ProjectForm';
import { remember, remembered, useProjects, useShownProjects } from './Frame';

const VIEWS: { label: string; icon: IconName; path: string }[] = [
  { label: 'Board', icon: 'board', path: '/' },
  { label: 'Backlog', icon: 'list', path: '/backlog' },
  { label: 'Cycles', icon: 'clock', path: '/cycles' },
];

export function WorkMenu() {
  const { can } = useSession();
  const projects = useProjects();
  const path = usePath();
  const inAddress = useSearch().get('project');
  const [making, setMaking] = useState(false);

  // An item belongs to its project, which its key starts with.
  const ofItem = /^\/items\/(.+)-\d+$/.exec(path)?.[1];
  const here = useShownProjects(projects.data);
  const wanted = ofItem ?? inAddress ?? remembered();
  const current = here.find((project) => project.key === wanted) ?? here[0];
  const view = VIEWS.find((each) => each.path === path)?.path ?? (path.startsWith('/items/') ? '/' : undefined);
  const { shown, more } = useFolded(here, (project) => project.key === current?.key);
  const to = (page: string, key: string) => `${page}?project=${encodeURIComponent(key)}`;

  async function saved(key: string) {
    setMaking(false);
    remember(key);
    await projects.refetch();
    navigate(to(view ?? '/', key));
  }

  const add = can('projects:write') && (
    <Button variant="quiet" icon="plus" onClick={() => setMaking(true)}>
      New project
    </Button>
  );
  if (!projects.data || (shown.length === 0 && !add)) return null;

  return (
    <MenuSection title="Projects">
      <ul>
        {shown.map((project) => (
          <li key={project.key}>
            <Link href={to(view ?? '/', project.key)} aria-current={project === current ? 'true' : undefined}>
              {project.name}
              <WorkspaceName workspace={project.workspace} />
            </Link>
            {project === current && (
              <ul className="pl-side__sub" aria-label={`Pages of ${project.name}`}>
                {VIEWS.map((each) => (
                  <li key={each.path}>
                    <Link href={to(each.path, project.key)} aria-current={view === each.path ? 'page' : undefined}>
                      <Icon name={each.icon} size={16} />
                      {each.label}
                    </Link>
                  </li>
                ))}
              </ul>
            )}
          </li>
        ))}
      </ul>
      {more}
      {add}
      <Dialog open={making} title="New project" onClose={() => setMaking(false)}>
        <ProjectForm projects={projects.data} onCancel={() => setMaking(false)} onSaved={(key) => void saved(key)} />
      </Dialog>
    </MenuSection>
  );
}
