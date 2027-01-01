import { Checkbox } from '@polder/ui';

/** The terms of this installation, as Hub sends them. */
export interface Terms {
  terms_url: string;
  privacy_url: string;
}

/** Never ticked by itself. */
export function AcceptTerms({
  terms,
  accepted,
  onChange,
}: {
  terms: Terms;
  accepted: boolean;
  onChange: (accepted: boolean) => void;
}) {
  return (
    <div>
      <Checkbox
        label="I accept the terms of service"
        checked={accepted}
        onChange={(event) => onChange(event.target.checked)}
        required
      />
      <p className="pl-muted">
        Read the{' '}
        <a href={terms.terms_url} target="_blank" rel="noopener noreferrer">
          terms of service
        </a>{' '}
        and the{' '}
        <a href={terms.privacy_url} target="_blank" rel="noopener noreferrer">
          privacy statement
        </a>
        .
      </p>
    </div>
  );
}
