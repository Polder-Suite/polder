import { useState } from 'react';
import { api, Button, ErrorState, Gate, TextField, useSubmit, type DoorProps, type Session } from '@polder/ui';
import { AcceptTerms, type Terms } from './AcceptTerms';

/** What `POST /v1/github/finish` answers for someone without an account. */
export interface Needed {
  state: string;
  suggested_name: string;
  terms: Terms | null;
}

/** The body of a finished sign-in. */
export type Finished = Session & { return_to: string; is_new: boolean };

/** Someone new names their organisation. Nothing is made before they send it. */
export function NameOrganisation({
  product,
  needed,
  onMade,
}: {
  product: DoorProps['product'];
  needed: Needed;
  onMade: (finished: Finished) => void;
}) {
  const [name, setName] = useState(needed.suggested_name);
  const [accepted, setAccepted] = useState(false);
  const { busy, error, onSubmit } = useSubmit(async () => {
    const body = { state: needed.state, organisation: name.trim(), accept_terms: needed.terms ? accepted : undefined };
    onMade(await api.post<Finished>('/v1/github/organisation', body));
  });

  return (
    <Gate product={product} title="Create an organisation">
      <p>You have no account here yet. Were you invited? Then open your invitation link instead.</p>
      {error !== undefined && <ErrorState error={error} />}
      <form className="pl-stack" onSubmit={onSubmit}>
        <TextField
          label="Organisation name"
          hint="Your company or team."
          value={name}
          onChange={(event) => setName(event.target.value)}
          autoComplete="organization"
          maxLength={100}
          autoFocus
          required
        />
        {needed.terms && <AcceptTerms terms={needed.terms} accepted={accepted} onChange={setAccepted} />}
        <Button type="submit" size="large" busy={busy} disabled={Boolean(needed.terms) && !accepted}>
          Create organisation
        </Button>
      </form>
    </Gate>
  );
}
