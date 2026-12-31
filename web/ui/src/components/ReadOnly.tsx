import { useWorkspaces } from '../workspaces';

/**
 * Said once on a page where the buttons to change things are missing, because you are not
 * a member or the workspace is archived. With `workspace` it is about one thing. Without
 * it, about the workspace you are in.
 */
export function ReadOnly({ workspace }: { workspace?: string | null }) {
  const { all, current, canChange, canMake } = useWorkspaces();
  const about = workspace === undefined ? current : workspace;
  if (workspace === undefined ? canMake : canChange(workspace)) return null;
  // With none that you can see, that is said above the page.
  if (about === null) return null;
  const archived = all.some((one) => one.key === about && one.archived);
  return (
    <p className="pl-muted">
      {archived && canChange(about)
        ? 'This workspace is archived, so nothing new can be made in it.'
        : 'You can read this, but not change it. An admin of the workspace can add you.'}
    </p>
  );
}
