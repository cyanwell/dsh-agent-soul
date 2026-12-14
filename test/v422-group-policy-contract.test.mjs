import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { createEventDecider } from '../src/events/decide.mjs'
import { DEFAULT_GROUP_POLICY, GROUP_POLICY_CONTRACT, normalizeGroupPolicy, policyFor, decideGroupReply, inQuietHours } from '../src/events/policy.mjs'

const contract = JSON.parse(readFileSync(new URL('../contracts/group-policy.v1.json', import.meta.url), 'utf8'))

test('v4.2.2 shared group policy contract metadata, profiles, and defaults', () => {
  assert.equal(contract.schemaVersion, 'group-policy.v1')
  assert.equal(contract.policyVersion, 'v1')
  assert.equal(GROUP_POLICY_CONTRACT.schemaVersion, contract.schemaVersion)
  assert.equal(DEFAULT_GROUP_POLICY.engageSec, 300)
  for (const [key, value] of Object.entries(contract.profiles['legacy-node-v1'].policy)) assert.deepEqual(normalizeGroupPolicy({})[key], value, 'default:' + key)
  assert.equal(contract.profiles['legacy-rust-v1'].policy.engageSec, 180)
  assert.equal(contract.profiles['unified-v1'].policy.engageSec, 300)
  assert.equal(normalizeGroupPolicy({}).schemaVersion, contract.schemaVersion)
  assert.equal(policyFor({}, {}, 'g').policyVersion, contract.policyVersion)
})

test('test_v422_shared_contract_golden_vectors', () => {
  for (const vector of contract.goldenVectors) {
    if (vector.operation === 'normalize') {
      const result = normalizeGroupPolicy(vector.input)
      for (const [key, value] of Object.entries(vector.expected)) assert.deepEqual(result[key], value, vector.id + ':' + key)
      if (vector.nonFiniteField) {
        for (const invalid of [Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY]) {
          const bad = normalizeGroupPolicy({ [vector.nonFiniteField]: invalid })
          assert.equal(bad[vector.nonFiniteField], DEFAULT_GROUP_POLICY[vector.nonFiniteField], vector.id)
        }
      }
    } else if (vector.operation === 'quietHours') {
      vector.hours.forEach((hour, index) => assert.equal(inQuietHours(hour, vector.quietHours), vector.expected[index], vector.id + ':' + hour))
    } else if (vector.operation === 'decision') {
      const policy = normalizeGroupPolicy({ ...vector.policy, minRecentMessages: 0, quietHours: [0, 0], wakeWords: [] })
      const decision = decideGroupReply({ policy, text: '', mentioned: Boolean(vector.mentioned), repliedToBot: Boolean(vector.repliedToBot), fromOwner: Boolean(vector.fromOwner), now: vector.now ?? 100000, hour: 12, recentTimes: [], interjectTimes: [], botReplyTimes: vector.botReplyTimes || [], engagedUntil: vector.engagedUntil || 0, relevance: 1, rand: () => 0.99 })
      assert.equal(decision.reply, vector.expected.reply, vector.id)
      assert.equal(decision.mode, vector.expected.mode, vector.id)
    } else if (vector.operation === 'private') {
      const frame = { event_id: 'f1', created_at: new Date(0).toISOString(), payload: { user_id: '10001', self_id: '20002', message: [{ type: 'text', data: { text: 'hello' } }] } }
      const decider = createEventDecider({ store: { readAll: () => [frame] }, policy: { interjectChance: 0 } })
      const result = decider.decide({ id: 'private-test', chatId: 'private:10001', frameIds: ['f1'] })
      assert.equal(result.reply, vector.expected.reply, vector.id)
      assert.equal(result.mode, 'must', vector.id)
    } else {
      assert.fail('Unsupported golden vector operation ' + vector.operation)
    }
  }
})

test('normalization rejects malformed quiet intervals and cleans override lists', () => {
  const result = policyFor({ interjectChance: Infinity, quietHours: [24, -1] }, { g: { wakeWords: ['  ', ' hi '] } }, 'g')
  assert.equal(result.interjectChance, DEFAULT_GROUP_POLICY.interjectChance)
  assert.deepEqual(result.quietHours, DEFAULT_GROUP_POLICY.quietHours)
  assert.deepEqual(result.wakeWords, ['hi'])
})
