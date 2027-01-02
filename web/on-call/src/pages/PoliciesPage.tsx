import {
  api,
  Banner,
  Button,
  EmptyState,
  Link,
  Loaded,
  navigate,
  PageHeader,
  StatusTag,
  useData,
  useSearch,
  useSession,
  useWorkspaces,
  ReadOnly,
} from '@polder/ui';
import { PolicyChain } from '../components/PolicyChain';
import { PolicyForm } from '../components/PolicyForm';
import { WhoWouldBePaged } from '../components/WhoWouldBePaged';
import type { ListedPolicy, Schedule } from '../model';

export function PoliciesPage() {
  const session = useSession();
  const data = useData('policies', async (signal) => {
    const [policies, schedules] = await Promise.all([
      api.all<ListedPolicy>('/v1/escalation-policies', { signal }),
      session.can('schedules:read') ? api.all<Schedule>('/v1/schedules', { signal }) : [],
    ]);
    return { policies, schedules };
  });
  const { current, many, canMake } = useWorkspaces();
  const canWrite = session.can('policies:write') && canMake;
  const here = (policy: ListedPolicy) => current === null || policy.workspace === current;
  const creating = useSearch().has('new') && canWrite;
  const add = canWrite && !creating && (
    <Button icon="plus" onClick={() => navigate('/policies?new')}>
      New policy
    </Button>
  );

  return (
    <>
      <PageHeader title={creating ? 'New policy' : 'Who gets paged, and when'} actions={add} column>
        An escalation policy pages one step after the other, until someone acknowledges.
      </PageHeader>
      <ReadOnly />
      <Loaded data={data}>
        {({ policies, schedules }) =>
          creating ? (
            <PolicyForm
              others={policies}
              schedules={schedules}
              onCancel={() => navigate('/policies', { replace: true })}
              onSaved={(id) => navigate(`/policies/${id}`)}
            />
          ) : policies.filter(here).length === 0 ? (
            <EmptyState title={many ? 'This workspace has no policies' : 'There are no policies yet'} action={add}>
              Without a policy, an alert pages nobody.
            </EmptyState>
          ) : (
            <>
              {!policies.filter(here).some((policy) => policy.default) && (
                <Banner tone="warning" title="There is no default policy.">
                  An alert for a service that no policy lists pages nobody.
                </Banner>
              )}
              {policies.filter(here).map((policy) => (
                <section key={policy.id} className="pl-stack" aria-labelledby={`policy-${policy.id}`}>
                  <div className="oc-section">
                    <h2 id={`policy-${policy.id}`}>
                      <Link href={`/policies/${policy.id}`}>{policy.name}</Link>
                    </h2>
                    {policy.default && <StatusTag tone="progress">Default</StatusTag>}
                    <p className="pl-muted">{usedBy(policy)}</p>
                  </div>
                  <PolicyChain steps={policy.steps} schedules={schedules} />
                </section>
              ))}
              <WhoWouldBePaged services={policies.flatMap((policy) => policy.services)} />
            </>
          )
        }
      </Loaded>
    </>
  );
}

export function usedBy(policy: { services: string[]; default: boolean }) {
  if (policy.services.length === 0) {
    return policy.default ? 'Used by every service without its own policy.' : 'Used by no service yet.';
  }
  const rest = policy.default ? ', and by every service without its own policy' : '';
  return `Used by ${policy.services.join(', ')}${rest}.`;
}
