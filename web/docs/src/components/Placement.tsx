/** Under which page, and where among the pages next to it. */
import { Select } from '@polder/ui';
import type { TreeNode } from '../data';
import { flatten, pathTo } from './Tree';

/** The pages that would be next to `page` under `parent`, without the page itself. */
export function siblingsOf(tree: TreeNode[], parent: string, page?: string): TreeNode[] {
  const list = parent ? (pathTo(tree, parent)?.at(-1)?.children ?? []) : tree;
  return list.filter((node) => node.id !== page);
}

export function Placement({ tree, page, parent, position, onChange }: {
  tree: TreeNode[];
  /** Not there yet for a new page. */
  page?: string;
  /** Empty for the top of the workspace. */
  parent: string;
  /** The place from 0, among the pages with the same parent. */
  position: string;
  onChange: (parent: string, position: string) => void;
}) {
  const siblings = siblingsOf(tree, parent, page);
  // A page cannot go under itself.
  const parents = flatten(tree, page);
  const place = Math.min(Number(position), siblings.length);
  return (
    <div className="dc-pair">
      <Select
        label="Under"
        value={parent}
        onChange={(event) =>
          onChange(event.target.value, String(siblingsOf(tree, event.target.value, page).length))
        }
      >
        <option value="">Top of the workspace</option>
        {parents.map(({ node, depth }) => (
          <option key={node.id} value={node.id}>
            {`${'\u2003'.repeat(depth)}${node.title}`}
          </option>
        ))}
      </Select>
      <Select label="Position" value={String(place)} onChange={(event) => onChange(parent, event.target.value)}>
        {siblings.map((_, index) => (
          <option key={index} value={index}>
            {index === 0 ? 'First' : `After ${siblings[index - 1]!.title}`}
          </option>
        ))}
        <option value={siblings.length}>Last</option>
      </Select>
    </div>
  );
}
