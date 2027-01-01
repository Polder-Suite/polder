/** The text of a page: written as it is shown, or as the Markdown that is stored. */
import type { ReactNode } from 'react';
import { TextArea } from '@polder/ui';
import { MAX_BODY } from '../data';
import { RichText } from './RichText';

export function MarkdownEditor({ value, onChange, source, actions, children, autoFocus }: {
  value: string;
  onChange: (value: string) => void;
  /** Shows the Markdown. */
  source: boolean;
  actions?: ReactNode;
  /** Above the text, such as the title. */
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
      </>
    );
  }
  return (
    <>
      <RichText label="Text" value={value} onChange={onChange} actions={actions} autoFocus={autoFocus}>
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
