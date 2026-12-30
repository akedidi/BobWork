import { test } from 'node:test'
import assert from 'node:assert/strict'
import { sessionExecutionStatus } from './agentOutcome.ts'
test('desktop and connected mobile never complete or cancel an approval wait', () => {
  assert.equal(sessionExecutionStatus({success:true,awaitingPermission:true}),'awaiting_approval')
  assert.equal(sessionExecutionStatus({success:false,awaitingPermission:true}),'awaiting_approval')
  assert.equal(sessionExecutionStatus({success:true,cancelled:true,awaitingPermission:true}),'cancelled')
})
test('legacy events remain readable and contradictory success is rejected', () => {
  assert.equal(sessionExecutionStatus({success:true}),'completed')
  assert.equal(sessionExecutionStatus({success:true,error:'failed output'}),'failed')
  assert.equal(sessionExecutionStatus({}),'failed')
})
