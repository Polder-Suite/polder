/** The text of a page: written as it is shown, or as the Markdown that is stored. */
import type { ReactNode } from 'react';
import { TextArea } from '@polder/ui';
import { MAX_BODY } from '../data';
import { RichText } from './RichText';

export function MarkdownEditor({ value, onChange, source, actions, above, children, autoFocus }: {
  value: string;
  onChange: (value: string) => void;
  /** Shows the Markdown. */
  source: boolean;
  actions?: ReactNode;
  /** Above the sheet, such as where the page is. */
  above?: ReactNode;
  /** On the sheet, above the text, such as the title. */
  children?: ReactNode;
  autoFocus?: boolean;
}) {
  const tooLong = value.length > MAX_BODY ? 'This text is too long to save.' : undefined;

  if (source) {
    return (
      <>
        <div className="dc-bar">
          <div className="dc-bar__actions">{actions}</div>
        </div>
        {above}
        <div className="dc-sheet pl-stack">
          {children}
          <div className="dc-source">
            <TextArea
              label="Text"
              hint="Markdown."
              error={tooLong}
              rows={20}
              value={value}
              onChange={(event) => onChange(event.target.value)}
              maxLength={MAX_BODY}
            />
          </div>
        </div>
      </>
    );
  }
  return (
    <>
      <RichText label="Text" value={value} onChange={onChange} actions={actions} above={above} autoFocus={autoFocus}>
        {children}
      </RichText>
      {tooLong && (
        <p className="dc-too-long" role="alert">
          {tooLong}
        </p>
      )}
    </>
  );
}
