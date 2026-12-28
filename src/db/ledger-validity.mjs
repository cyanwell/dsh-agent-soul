// For live reads respect the existing ledger-service rule: a registered
// retirement is effective until an independently authorized new assertion.
// Never infer reactivation from the absence of a readable replacement.
export function ledgerSupersededSql(db) {
  const found=db.prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name='mo_ledger_supersede'").get();
  if(!found)return 'NULL AS superseded';
  // Indexed by idx_mo_supersede_old. Only project a bit, not another
  // record's id, reason, text or audience. A malformed schema must surface.
  return 'EXISTS(SELECT 1 FROM mo_ledger_supersede retired WHERE retired.old_mo_id=m.row_id) AS superseded';
}
