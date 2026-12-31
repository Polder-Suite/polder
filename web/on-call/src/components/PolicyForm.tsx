import { useState, type FormEvent } from 'react';
import {
  api,
  ApiError,
  Banner,
  Button,
  Checkbox,
  ErrorState,
  KEY_PATTERN,
  Select,
  suggestKey,
  TextField,
  useWorkspaces,
  } from '@polder/ui';
import { useMembers, useNames } from '../common';
import { METHODS, type ListedPolicy, type Method, type Policy, type Schedule, type Step } from '../model';

const LONGEST_WAIT = 7 * 24 * 60;
const KEY = /^[a-z0-9_-]{1,64}$/;

interface Draft {
  /** Only to keep the fields of a step together while steps are removed. */
  row: number;
  after: string;
  /** `person:noor` or `schedule:payments`, empty when not chosen. */
  target: string;
  notify: Method[];
}

function draft(row: number, step?: Step, after = 0): Draft {
  const target = !step ? '' : step.person !== undefined ? `person:${step.person}` : `schedule:${step.schedule}`;
  return { row, after: String(step?.after_minutes ?? after), target, notify: step?.notify ?? ['push'] };
}

/** The rules of the API, checked before sending. */
function problems(steps: Draft[]) {
  return steps.map((step, index) => {
    const after = Number(step.after);
    const before = index > 0 ? Number(steps[index - 1]!.after) : -1;
    return {
      after:
        step.after === '' || !Number.isInteger(after) || after < 0 || after > LONGEST_WAIT
          ? `Use a whole number of minutes from 0 to ${LONGEST_WAIT}.`
          : after <= before
            ? `Use more than ${before}, the wait of the step before this one.`
            : undefined,
      target: step.target ? undefined : 'Choose who is paged.',
      notify: step.notify.length ? undefined : 'Choose at least one way to notify.',
    };
  });
}

function serviceKeys(text: string) {
  return [...new Set(text.split(/[\s,]+/).filter(Boolean))];
}

export function PolicyForm({
  id,
  policy,
  etag,
  others,
  schedules,
  onSaved,
  onCancel,
  onReload,
}: {
  /** Leave out to make a new policy. */
  id?: string;
  policy?: Policy;
  etag?: string | null;
  /** Every saved policy, to warn about keys and the default. */
  others: ListedPolicy[];
  schedules: Schedule[];
  onSaved: (id: string) => void;
  onCancel: () => void;
  onReload?: () => Promise<void>;
}) {
  const [name, setName] = useState(policy?.name ?? '');
  const [typedKey, setKey] = useState<string>();
  const [services, setServices] = useState(policy?.services.join(', ') ?? '');
  const { current } = useWorkspaces();
  // Where the policy is, and where a new one is made.
  const workspace = policy?.workspace ?? current;
  const people = useMembers(workspace);
  const { name: nameOf } = useNames();
  const here = (one: { workspace?: string }) => workspace === null || one.workspace === workspace;
  const [isDefault, setDefault] = useState(policy?.default ?? !others.some(here));
  const [steps, setSteps] = useState(() => policy?.steps.map((step, row) => draft(row, step)) ?? [draft(0)]);
  const [tried, setTried] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const key = id ?? typedKey ?? suggestKey(name);
  const clash = !id && others.some((other) => other.id === key);
  const found = problems(steps);
  const badService = serviceKeys(services).find((service) => !KEY.test(service));
  const stale = error instanceof ApiError && error.status === 412;
  const currentDefault = others.find((other) => other.default && other.id !== key && here(other));
  const offered = schedules.filter(here);

  function change(row: number, values: Partial<Draft>) {
    setSteps(steps.map((step) => (step.row === row ? { ...step, ...values } : step)));
  }

  function add() {
    const last = steps.at(-1);
    setSteps([...steps, draft((last?.row ?? 0) + 1, undefined, last ? Number(last.after) + 5 : 0)]);
  }

  async function save(event: FormEvent) {
    event.preventDefault();
    setTried(true);
    const wrong = found.some((step) => step.after || step.target || step.notify);
    if (!name.trim() || !KEY.test(key) || clash || badService || wrong) return;
    setBusy(true);
    setError(undefined);
    const body: Policy = {
      name: name.trim(),
      ...(!id && current !== null ? { workspace: current } : {}),
      services: serviceKeys(services),
      default: isDefault,
      steps: steps.map((step) => {
        const split = step.target.indexOf(':');
        const value = step.target.slice(split + 1);
        const rest = { after_minutes: Number(step.after), notify: step.notify };
        return step.target.startsWith('person:') ? { ...rest, person: value } : { ...rest, schedule: value };
      }),
    };
    try {
      await api.put(`/v1/escalation-policies/${encodeURIComponent(key)}`, body, { ifMatch: etag ?? undefined });
      onSaved(key);
    } catch (caught) {
      setError(caught);
      setBusy(false);
    }
  }

  return (
    <form className="pl-stack oc-form" onSubmit={save} noValidate aria-label={id ? 'Edit policy' : 'New policy'}>
      {stale ? (
        <Banner
          tone="danger"
          title="Someone else changed this policy."
          action={
            onReload && (
              <Button variant="secondary" onClick={() => void onReload().catch(setError)}>
                Load their version
              </Button>
            )
          }
        >
          Your changes are not saved. Load their version, then make your changes again.
        </Banner>
      ) : (
        error !== undefined && <ErrorState error={error} />
      )}
      <TextField
        label="Name"
        value={name}
        error={tried && !name.trim() ? 'Give the policy a name.' : undefined}
        onChange={(event) => setName(event.target.value)}
      />
      {!id && (
        <TextField
          label="Key"
          hint="Lowercase letters, digits, hyphens and underscores. It cannot be changed later."
          error={
            clash
              ? 'A policy already has this key. Choose another one.'
              : tried && !KEY.test(key)
                ? 'Use lowercase letters, digits, hyphens and underscores.'
                : undefined
          }
          value={key}
          onChange={(event) => setKey(event.target.value)}
          pattern={KEY_PATTERN}
        />
      )}
      <TextField
        label="Services"
        hint="Service keys with commas between them, such as checkout-api, ledger."
        error={badService ? `${badService} is not a service key. Use lowercase letters, digits, hyphens and underscores.` : undefined}
        value={services}
        onChange={(event) => setServices(event.target.value)}
        autoCapitalize="none"
      />
      <Checkbox
        label="Default policy"
        hint={
          currentDefault
            ? `For every service without a policy. It takes over from ${currentDefault.name}.`
            : 'For every service without a policy.'
        }
        checked={isDefault}
        onChange={(event) => setDefault(event.target.checked)}
      />
      {steps.map((step, index) => (
        <fieldset key={step.row} className="oc-fieldset">
          <legend>Step {index + 1}</legend>
          <TextField
            label="Minutes after the alert starts"
            type="number"
            min={0}
            max={LONGEST_WAIT}
            value={step.after}
            error={tried ? found[index]!.after : undefined}
            onChange={(event) => change(step.row, { after: event.target.value })}
          />
          <Select
            label="Who is paged"
            value={step.target}
            error={tried ? found[index]!.target : undefined}
            onChange={(event) => change(step.row, { target: event.target.value })}
          >
            <option value="">Choose a person or schedule</option>
            <optgroup label="Schedules">
              {offered.map((schedule) => (
                <option key={schedule.id} value={`schedule:${schedule.id}`}>
                  Schedule: {schedule.name}
                </option>
              ))}
            </optgroup>
            <optgroup label="People">
              {people.map((person) => (
                <option key={person.key} value={`person:${person.key}`}>
                  {person.name}
                </option>
              ))}
              {/* Who is in the step already stays in the list, so that it is not silently lost. */}
              {step.target.startsWith('person:') && !people.some((person) => `person:${person.key}` === step.target) && (
                <option value={step.target}>{nameOf(step.target.slice('person:'.length))}</option>
              )}
            </optgroup>
          </Select>
          <div className="pl-row" role="group" aria-label={`How step ${index + 1} notifies`}>
            {METHODS.map((method) => (
              <Checkbox
                key={method.value}
                label={method.label}
                checked={step.notify.includes(method.value)}
                onChange={(event) =>
                  change(step.row, {
                    notify: METHODS.map((each) => each.value).filter((value) =>
                      value === method.value ? event.target.checked : step.notify.includes(value),
                    ),
                  })
                }
              />
            ))}
          </div>
          {tried && found[index]!.notify && <p className="oc-error">{found[index]!.notify}</p>}
          {steps.length > 1 && (
            <div className="pl-row">
              <Button variant="quiet" onClick={() => setSteps(steps.filter((each) => each.row !== step.row))}>
                Remove step {index + 1}
              </Button>
            </div>
          )}
        </fieldset>
      ))}
      <div className="pl-row">
        <Button variant="secondary" icon="plus" onClick={add} disabled={steps.length >= 20}>
          Add a step
        </Button>
      </div>
      <div className="pl-actions">
        <Button variant="secondary" onClick={onCancel}>
          Cancel
        </Button>
        <Button type="submit" busy={busy}>
          Save policy
        </Button>
      </div>
    </form>
  );
}
