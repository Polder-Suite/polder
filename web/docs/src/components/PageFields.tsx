/** The fields of a page, for writing a new one and for changing one. */
import { Select, TextField } from '@polder/ui';
import type { TreeNode } from '../data';
import { MarkdownEditor } from './MarkdownEditor';
import { Placement } from './Placement';

export type Field = 'title' | 'body' | 'kind' | 'services' | 'parent' | 'position';

interface Fields {
  value: (field: Field) => string;
  set: (field: Field, value: string) => void;
}

export function PageFields({ draft, tree, page, base, note, onNote, autoFocus }: {
  draft: Fields;
  /** The pages of the workspace of the page. */
  tree: TreeNode[];
  /** Not there yet for a new page. */
  page?: string;
  base: string;
  note: string;
  onNote: (note: string) => void;
  autoFocus?: boolean;
}) {
  return (
    <>
      <TextField
        label="Title"
        value={draft.value('title')}
        onChange={(event) => draft.set('title', event.target.value)}
        maxLength={200}
        required
        autoFocus={autoFocus}
      />
      <MarkdownEditor value={draft.value('body')} onChange={(value) => draft.set('body', value)} base={base} />
      <div className="dc-pair">
        <Select
          label="Kind"
          value={draft.value('kind')}
          onChange={(event) => draft.set('kind', event.target.value)}
          options={[
            { value: 'page', label: 'Page' },
            { value: 'runbook', label: 'Runbook' },
          ]}
        />
        <TextField
          label="Services"
          hint="Service keys, separated by commas or spaces. A runbook is found by them."
          value={draft.value('services')}
          onChange={(event) => draft.set('services', event.target.value)}
        />
      </div>
      <Placement
        tree={tree}
        page={page}
        parent={draft.value('parent')}
        position={draft.value('position')}
        onChange={(parent, position) => {
          draft.set('parent', parent);
          draft.set('position', position);
        }}
      />
      <TextField
        label="Note about this change"
        hint="Optional. It is kept in the history."
        value={note}
        onChange={(event) => onNote(event.target.value)}
        maxLength={500}
      />
    </>
  );
}
