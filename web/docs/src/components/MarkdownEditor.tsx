/** The text of a page: written as it is shown, or as the Markdown that is stored. */
import { useState } from 'react';
import { Tabs, TextArea } from '@polder/ui';
import { MAX_BODY } from '../data';
import { RichText } from './RichText';

export function MarkdownEditor({ value, onChange }: {
  value: string;
  onChange: (value: string) => void;
}) {
  const [tab, setTab] = useState('Write');
  const tooLong = value.length > MAX_BODY ? 'This text is too long to save.' : undefined;

  return (
    <Tabs label="Text" items={['Write', 'Markdown']} value={tab} onChange={setTab}>
      {tab === 'Write' ? (
        <div className="pl-stack">
          <RichText label="Text" value={value} onChange={onChange} />
          {tooLong && (
            <p className="dc-too-long" role="alert">
              {tooLong}
            </p>
          )}
        </div>
      ) : (
        <div className="dc-editor">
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
      )}
    </Tabs>
  );
}
