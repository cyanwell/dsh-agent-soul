// Pure v2.1 committee voting & tally engine.
// Rules:
// - 4 vote types: approve / limited / reject / abstain (abstain & timeout excluded from denominator).
// - effectiveApprove = approve + (acceptConditions ? limited : 0)
// - effectiveReject  = reject  + (acceptConditions ? 0 : limited)
// - 0 valid votes -> failed (chair cannot pass an agenda with zero valid member votes).
// - chair_vote is a tie-breaker ONLY: applied solely when effectiveApprove === effectiveReject && validVotes > 0.
// - veto takes precedence when vetoAuthorized && veto (counts are preserved).
// - userDecision ('approve' | 'reject') has final authority and clears awaiting_user.

export const VALID_VOTES = ['approve', 'limited', 'reject', 'abstain'];
export const VALID_CHAIR_VOTES = ['approve', 'reject', 'abstain'];
export const VALID_USER_DECISIONS = ['approve', 'reject', 'defer'];

export function normalizeVote(vote) {
  const s = String(vote || '').trim().toLowerCase();
  return VALID_VOTES.includes(s) ? s : 'abstain';
}

export function normalizeChairVote(vote) {
  const s = String(vote || '').trim().toLowerCase();
  return VALID_CHAIR_VOTES.includes(s) ? s : 'abstain';
}

export function normalizeUserDecision(decision) {
  const s = String(decision || '').trim().toLowerCase();
  return VALID_USER_DECISIONS.includes(s) ? s : '';
}

function toList(reports) {
  if (!reports) return [];
  if (reports instanceof Map) return Array.from(reports.values());
  if (Array.isArray(reports)) return reports;
  return [];
}

export function computeTally(reports, options = {}) {
  const list = toList(reports);
  const acceptConditions = options.acceptConditions === undefined ? true : Boolean(options.acceptConditions);
  const chairVote = normalizeChairVote(options.chairVote);
  const vetoAuthorized = Boolean(options.vetoAuthorized);
  const veto = Boolean(options.veto);
  const userDecision = normalizeUserDecision(options.userDecision);

  let approve = 0;
  let limited = 0;
  let reject = 0;
  let abstain = 0;
  for (const r of list) {
    const v = normalizeVote(r && r.vote);
    if (v === 'approve') approve++;
    else if (v === 'limited') limited++;
    else if (v === 'reject') reject++;
    else abstain++;
  }

  const effectiveApprove = approve + (acceptConditions ? limited : 0);
  const effectiveReject = reject + (acceptConditions ? 0 : limited);
  const validVotes = effectiveApprove + effectiveReject;
  const isTie = validVotes > 0 && effectiveApprove === effectiveReject;
  const chairVoteApplied = isTie && (chairVote === 'approve' || chairVote === 'reject');

  const totalApprove = effectiveApprove + (chairVoteApplied && chairVote === 'approve' ? 1 : 0);
  const totalReject = effectiveReject + (chairVoteApplied && chairVote === 'reject' ? 1 : 0);

  let outcome;
  if (validVotes === 0) {
    outcome = 'failed';
  } else if (totalApprove > totalReject) {
    outcome = 'passed';
  } else if (totalReject > totalApprove) {
    outcome = 'rejected';
  } else {
    outcome = 'tie';
  }

  const vetoed = Boolean(vetoAuthorized && veto);
  if (vetoed) {
    outcome = 'vetoed';
  }

  let awaiting_user = true;
  if (userDecision === 'approve') {
    outcome = 'passed';
    awaiting_user = false;
  } else if (userDecision === 'reject') {
    outcome = 'rejected';
    awaiting_user = false;
  }

  return {
    approve,
    limited,
    reject,
    abstain,
    validVotes,
    effectiveApprove,
    effectiveReject,
    isTie,
    chairVote,
    chairVoteApplied,
    totalApprove,
    totalReject,
    acceptConditions,
    veto: vetoed,
    outcome,
    awaiting_user,
    userDecision: userDecision || null,
  };
}

export function computeRoundSummary(round, reports, willContinue) {
  const list = toList(reports);
  let approve = 0;
  let limited = 0;
  let reject = 0;
  let abstain = 0;
  let conditionCount = 0;
  let replanRequested = false;

  for (const r of list) {
    const v = normalizeVote(r && r.vote);
    if (v === 'approve') approve++;
    else if (v === 'limited') {
      limited++;
      if (Array.isArray(r.conditions)) conditionCount += r.conditions.length;
    } else if (v === 'reject') reject++;
    else abstain++;
    if (r && r.replan) replanRequested = true;
  }

  let outcome = 'pending';
  if (!willContinue) {
    const t = computeTally(list, { acceptConditions: true, chairVote: 'abstain' });
    outcome = t.outcome;
  }

  return {
    round,
    outcome,
    tally: { approve, limited, reject, abstain },
    conditionCount,
    replanRequested,
  };
}

export function recommendNext(outcome, { awaitingUser = true, replanRequested = false } = {}) {
  if (outcome === 'failed') return 'replan';
  if (outcome === 'vetoed') return 'none';
  if (outcome === 'tie') return 'resolve_tie';
  if (replanRequested) return 'replan';
  if (outcome === 'rejected') return 'replan';
  if (outcome === 'passed') return awaitingUser ? 'await_user_or_execute' : 'execute';
  return 'none';
}
