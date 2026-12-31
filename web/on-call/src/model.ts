/** The JSON of the On-call API. */

export type Status = 'triggered' | 'acknowledged' | 'resolved';
export type Severity = 1 | 2 | 3 | 4;

export interface Alert {
  id: string;
  /** Null when no policy handles it. */
  workspace: string | null;
  service: string;
  status: Status;
  severity: Severity;
  title: string;
  details: unknown;
  links: string[];
  event_count: number;
  triggered_at: string;
  acknowledged_at: string | null;
  acknowledged_by: string | null;
  resolved_at: string | null;
  next_step_at: string | null;
}

export interface Entry {
  at: string;
  kind: string;
  person: string | null;
  details: { actor?: string; step?: number; notify?: Method[]; event?: string };
}

export interface Rotation {
  /** In an answer: who is in it and has left the workspace. */
  not_members?: string[];
  name: string;
  /** Left out in a `PUT` keeps the schedule where it is. */
  workspace?: string;
  time_zone: string;
  /** `2027-01-04` */
  starts_on: string;
  /** `09:00:00` */
  handoff_time: string;
  shift_days: number;
  people: string[];
}

/** One item of `GET /v1/schedules`. */
export interface Schedule {
  id: string;
  workspace: string;
  name: string;
  time_zone: string;
  shift_days: number;
  people: string[];
  now: { person: string; until: string | null } | null;
}

export interface Planned {
  person: string;
  from: string;
  until: string;
  override_id: string | null;
}

export type Method = 'push' | 'sms' | 'call';

export const METHODS: { value: Method; label: string }[] = [
  { value: 'push', label: 'Push' },
  { value: 'sms', label: 'Text' },
  { value: 'call', label: 'Call' },
];

export type Step = { after_minutes: number; notify: Method[] } & (
  | { person: string; schedule?: never }
  | { schedule: string; person?: never }
);

export interface Policy {
  /** In an answer: who is in it and has left the workspace. */
  not_members?: string[];
  name: string;
  /** Left out in a `PUT` keeps the policy where it is. */
  workspace?: string;
  services: string[];
  default: boolean;
  steps: Step[];
}

export type ListedPolicy = Policy & { id: string; workspace: string };

export interface OnCallAnswer {
  service: string;
  workspace: string;
  at: string;
  policy: string;
  steps: { after_minutes: number; person: string | null; until: string | null }[];
}

export type IncidentStatus = 'investigating' | 'fixing' | 'monitoring' | 'resolved';
export type IncidentRole = 'lead' | 'investigator' | 'communication';
export type Audience = 'internal' | 'public';

/** One item of `GET /v1/incidents`. */
export interface Incident {
  key: string;
  workspace: string | null;
  title: string;
  severity: Severity;
  status: IncidentStatus;
  services: string[];
  from_alert: string | null;
  declared_at: string;
  declared_by: string;
  declared_actor: string;
  resolved_at: string | null;
  lead: string | null;
  investigator: string | null;
  communication: string | null;
}

export interface FollowUp {
  id: number;
  text: string;
  created_at: string;
  done_at: string | null;
  done_by: string | null;
}

export interface IncidentDetail extends Incident {
  alerts: {
    id: string;
    service: string;
    title: string;
    status: Status;
    severity: Severity;
    acknowledged_by: string | null;
  }[];
  follow_ups: FollowUp[];
}

export interface IncidentEntry {
  /** Empty for what comes from the alert. */
  id: string | null;
  at: string;
  source: 'incident' | 'alert';
  kind: string;
  person: string | null;
  actor: string | null;
  details: Entry['details'] & {
    severity?: number;
    text?: string;
    audience?: Audience;
    status?: IncidentStatus;
    role?: IncidentRole;
  } & { person?: string | null };
  corrects: string | null;
}
