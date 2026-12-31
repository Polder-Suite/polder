import { useState } from 'react';
import { api, Button, Link, Loaded, PageHeader, StatusTag, useData, useSession, useOpenedWorkspace, WorkspaceName } from '@polder/ui';
import { Announce } from '../common';
import { PolicyChain } from '../components/PolicyChain';
import { PolicyForm } from '../components/PolicyForm';
import { WhoWouldBePaged } from '../components/WhoWouldBePaged';
import type { ListedPolicy, Policy, Schedule } from '../model';
import { usedBy } from './PoliciesPage';

export function PolicyPage({ id }: { id: string }) {
  const session = useSession();
  const path = `/v1/escalation-policies/${encodeURIComponent(id)}`;
  const data = useData(path, async (signal) => {
    const [found, others, schedules] = await Promise.all([
      api.getWithETag<Policy>(path, { signal }),
      api.all<ListedPolicy>('/v1/escalation-policies', { signal }),
      session.can('schedules:read') ? api.all<Schedule>('/v1/schedules', { signal }) : [],
    ]);
    return { policy: found.data, etag: found.etag, others, schedules };
  });
  // What the form started from, so that a save cannot silently use a newer version.
  const [editing, setEditing] = useState<{ policy: Policy; etag: string | null }>();
  const [news, setNews] = useState('');
  const policy = data.data?.policy;
  useOpenedWorkspace(id, policy?.workspace);

  return (
    <>
      <PageHeader
        title={policy?.name ?? 'Escalation policy'}
        actions={
          policy &&
          !editing &&
          session.can('policies:write') && (
            <Button variant="secondary" onClick={() => setEditing({ policy, etag: data.data!.etag })}>
              Edit policy
            </Button>
          )
        }
      >
        {policy && usedBy(policy)}
      </PageHeader>
      <Announce>{news}</Announce>
      <Loaded data={data}>
        {({ policy: saved, others, schedules }) =>
          editing ? (
            <PolicyForm
              key={editing.etag}
              id={id}
              policy={editing.policy}
              etag={editing.etag}
              others={others}
              schedules={schedules}
              onCancel={() => setEditing(undefined)}
              onSaved={async () => {
                await data.refetch();
                setEditing(undefined);
                setNews('The policy is saved.');
              }}
              onReload={async () => {
                const latest = await api.getWithETag<Policy>(path);
                setEditing({ policy: latest.data, etag: latest.etag });
                await data.refetch();
              }}
            />
          ) : (
            <>
              <div className="pl-row">
                {saved.default && <StatusTag tone="progress">Default</StatusTag>}
                <WorkspaceName workspace={saved.workspace} always />
                <Link href="/policies">All policies</Link>
              </div>
              <PolicyChain steps={saved.steps} schedules={schedules} />
              <WhoWouldBePaged
                services={saved.services}
                initial={saved.services[0]}
              />
            </>
          )
        }
      </Loaded>
    </>
  );
}
