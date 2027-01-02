/**
 * A page that is being written, laid out as a page that is read: the bar with
 * the buttons, then the sheet with the title and the text where they will be. What is set less
 * often is behind Page settings. For a new page and for changing one.
 */
import { useLayoutEffect, useRef, useState, type FormEvent, type ReactNode } from 'react';
import { Button, Dialog, Select, TextField } from '@polder/ui';
import { serviceList, type TreeNode } from '../data';
import { KindTag } from '../parts';
import { useWidth } from '../width';
import { EmojiPicker } from './EmojiPicker';
import { MarkdownEditor } from './MarkdownEditor';
import { MoreMenu } from './MoreMenu';
import { Placement } from './Placement';

export type Field = 'title' | 'emoji' | 'body' | 'kind' | 'services' | 'parent' | 'position';

interface Fields {
  value: (field: Field) => string;
  set: (field: Field, value: string) => void;
}

export function PageFields({ draft, tree, page, note, onNote, focus, actions, menu, above }: {
  draft: Fields;
  /** The pages of the workspace of the page. */
  tree: TreeNode[];
  /** Not there yet for a new page. */
  page?: string;
  note: string;
  onNote: (note: string) => void;
  /** Where to start typing. */
  focus: 'title' | 'text';
  /** Such as Save and Close. */
  actions: ReactNode;
  /** More actions, behind one button. */
  menu?: ReactNode;
  /** Above the sheet, such as where the page is and what went wrong. */
  above?: ReactNode;
}) {
  const [source, setSource] = useState(false);
  const width = useWidth();
  const [settings, setSettings] = useState(false);
  const services = serviceList(draft.value('services'));

  function done(event: FormEvent) {
    event.preventDefault();
    // The page's own form is around this one.
    event.stopPropagation();
    setSettings(false);
  }

  return (
    <>
      <MarkdownEditor
        value={draft.value('body')}
        onChange={(value) => draft.set('body', value)}
        source={source}
        autoFocus={focus === 'text'}
        actions={
          <>
            {actions}
            <MoreMenu>
              <Button variant="quiet" onClick={() => setSource(!source)}>
                {source ? 'Edit as shown' : 'Edit as Markdown'}
              </Button>
              <Button variant="quiet" className="dc-widthtoggle" onClick={width.toggle}>
                {width.label}
              </Button>
              {menu}
            </MoreMenu>
          </>
        }
        above={
          <div className="dc-pagetop">
            {above}
            <div className="dc-meta">
              <KindTag kind={draft.value('kind') === 'runbook' ? 'runbook' : 'page'} />
              {services.length > 0 && <span>Services: {services.join(', ')}</span>}
              <Button variant="quiet" icon="settings" onClick={() => setSettings(true)}>
                Page settings
              </Button>
            </div>
          </div>
        }
      >
        <div className="dc-name">
          <EmojiPicker value={draft.value('emoji')} onChange={(emoji) => draft.set('emoji', emoji)} />
          <Title value={draft.value('title')} onChange={(title) => draft.set('title', title)} autoFocus={focus === 'title'} />
        </div>
      </MarkdownEditor>
      <Dialog open={settings} title="Page settings" onClose={() => setSettings(false)}>
        <form className="pl-stack" onSubmit={done}>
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
          <div className="pl-actions">
            <Button type="submit">Done</Button>
          </div>
        </form>
      </Dialog>
    </>
  );
}

/** The title as a heading that can be typed in. A long one goes on to the next line. */
function Title({ value, onChange, autoFocus }: { value: string; onChange: (title: string) => void; autoFocus: boolean }) {
  const area = useRef<HTMLTextAreaElement>(null);

  useLayoutEffect(() => {
    const field = area.current!;
    field.style.height = 'auto';
    if (field.scrollHeight) field.style.height = `${field.scrollHeight}px`;
  }, [value]);

  return (
    <textarea
      ref={area}
      className="dc-titlefield"
      aria-label="Title"
      placeholder="Page title"
      rows={1}
      value={value}
      maxLength={200}
      required
      autoFocus={autoFocus}
      onChange={(event) => onChange(event.target.value.replace(/[\r\n]+/g, ' '))}
      onKeyDown={(event) => {
        if (event.key !== 'Enter' || event.nativeEvent.isComposing) return;
        // A title is one line, so Enter goes on to the text.
        event.preventDefault();
        event.currentTarget.form?.querySelector<HTMLElement>('.ProseMirror, .dc-source textarea')?.focus();
      }}
    />
  );
}
