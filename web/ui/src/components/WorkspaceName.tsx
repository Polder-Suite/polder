import { useWorkspaceLabel, useWorkspaces } from '../workspaces';

/**
 * The workspace of a thing. In a list it only shows under "All workspaces". With
 * `always`, for the page of one thing, it shows whenever there is more than one.
 */
export function WorkspaceName({ workspace, always = false }: { workspace: string | null | undefined; always?: boolean }) {
  const label = useWorkspaceLabel();
  const { many, name } = useWorkspaces();
  const shown = always ? (many && workspace ? name(workspace) : undefined) : label(workspace);
  if (!shown) return null;
  return (
    <span className="pl-workspace">
      <span className="pl-hidden">Workspace: </span>
      {shown}
    </span>
  );
}
