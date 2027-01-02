import { useState } from 'react';
import {
  api,
  ApiError,
  Banner,
  browser,
  Button,
  Checkbox,
  ErrorState,
  Loaded,
  PageHeader,
  useData,
  useSubmit,
} from '@polder/ui';
import { SIGN_IN_PATH } from '../paths';
import { useProvider } from '../provider';

export const DELETE_ACCOUNT_PATH = '/delete-account';

/** One item of `GET /v1/account/deletion`. */
interface Outcome {
  name: string;
  /** Nobody else has an account there, so the organisation goes with the account. */
  deleted: boolean;
  /** Others stay and this person is their only admin. */
  needs_admin: boolean;
}

export function DeleteAccountPage() {
  const provider = useProvider();
  const preview = useData('/v1/account/deletion', (signal) =>
    api.get<{ organisations: Outcome[] }>('/v1/account/deletion', { signal }),
  );
  return (
    <>
      <PageHeader title="Delete account" column>
        Deletes your account and the link with your {provider?.name ?? 'sign-in'} account, signs you out everywhere and revokes your tokens.
        This cannot be undone.
      </PageHeader>
      <Loaded data={preview}>
        {({ organisations }) => <Confirm organisations={organisations} reload={() => void preview.refetch()} />}
      </Loaded>
    </>
  );
}

function Confirm({ organisations, reload }: { organisations: Outcome[]; reload: () => void }) {
  const going = organisations.filter((one) => one.deleted).map((one) => one.name);
  const staying = organisations.filter((one) => !one.deleted).map((one) => one.name);
  const stuck = organisations.filter((one) => one.needs_admin).map((one) => one.name);
  const [sure, setSure] = useState(false);
  const { busy, error, onSubmit } = useSubmit(async () => {
    try {
      await api.post('/v1/account/delete', { delete_organisations: going });
    } catch (caught) {
      // Something changed since the page was read, so show it as it is now and ask again.
      if (caught instanceof ApiError && caught.status === 409) {
        setSure(false);
        reload();
      }
      throw caught;
    }
    browser.go(SIGN_IN_PATH);
  });

  return (
    <div className="pl-stack pl-narrow">
      {going.length > 0 && (
        <Banner tone="danger" title="These are deleted too, with everything in them, in every product:">
          {going.join(', ')}. Nobody else has an account there.
        </Banner>
      )}
      {staying.length > 0 && (
        <p>
          In {staying.join(', ')} you are shown as "Deleted person". Pages, incidents, work items and other work of the
          team stay. Names that were typed into text are not changed.
        </p>
      )}
      <p>Products other than this one follow within a few minutes.</p>
      {error !== undefined && <ErrorState error={error} />}
      {stuck.length > 0 ? (
        <Banner tone="warning" title={`You are the only admin of ${stuck.join(', ')}.`}>
          Make someone else an admin there first, on the People page.
        </Banner>
      ) : (
        <form className="pl-stack" onSubmit={onSubmit}>
          <Checkbox
            label="I understand that this cannot be undone"
            checked={sure}
            onChange={(event) => setSure(event.target.checked)}
          />
          <div className="pl-actions">
            <Button type="submit" variant="danger" busy={busy} disabled={!sure}>
              Delete my account
            </Button>
          </div>
        </form>
      )}
    </div>
  );
}
