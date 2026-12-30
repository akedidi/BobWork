import { describe, expect, it } from 'vitest'
import { executionPlanFromActivities, executionPlanProgress, type PlanActivity } from './executionPlan'

describe('execution plan activity parsing', () => {
  it('uses the latest update_todo_list snapshot and normalizes statuses', () => {
    const plan = executionPlanFromActivities([
      {
        toolName: 'update_todo_list',
        payload: { parameters: { todos: [
          { content: 'Create the structure', status: 'in_progress' },
          { content: 'Write the files', status: 'pending' },
        ] } },
      },
      {
        toolName: 'mcp__plans__update_todo_list',
        receivedAt: '2026-09-07T20:00:00Z',
        payload: { parameters: { title: 'Project delivery', todos: [
          { id: 'one', content: 'Create the structure', status: 'completed' },
          { id: 'two', content: 'Write the files', status: 'in-progress' },
          { id: 'three', content: 'Run tests', status: 'pending' },
        ] } },
      },
    ])

    expect(plan?.title).toBe('Project delivery')
    expect(plan?.steps.map(step => step.status)).toEqual(['completed', 'running', 'pending'])
    expect(plan?.updatedAt).toBe('2026-09-07T20:00:00Z')
    expect(executionPlanProgress(plan!)).toEqual({ completed: 1, total: 3, percent: 33 })
  })

  it('supports string steps but ignores a single ordinary todo', () => {
    expect(executionPlanFromActivities([{ toolName: 'update_plan', payload: { steps: ['One', 'Two'] } }])?.steps).toHaveLength(2)
    expect(executionPlanFromActivities([{ toolName: 'update_plan', payload: { steps: ['Only one'] } }])).toBeNull()
  })

  it('ignores unrelated tool activity', () => {
    expect(executionPlanFromActivities([{ toolName: 'write_file', payload: { steps: ['One', 'Two'] } }])).toBeNull()
  })

  it('keeps plans longer than eight steps without truncation', () => {
    const steps = Array.from({ length: 12 }, (_, index) => ({ content: `Step ${index + 1}`, status: index === 0 ? 'in_progress' : 'pending' }))
    const plan = executionPlanFromActivities([{ toolName: 'update_todo_list', payload: { todos: steps } }])

    expect(plan?.steps).toHaveLength(12)
    expect(plan?.steps[11]?.title).toBe('Step 12')
  })

  it('parses the checkbox text emitted by the real Bob Shell update_todo_list tool', () => {
    const plan = executionPlanFromActivities([{
      eventType: 'tool_started',
      toolName: 'update_todo_list',
      payload: { parameters: { todos: '\n[x] Initialiser le projet\n[-] Créer l’interface\n[ ] Tester le résultat\n' } },
    }])

    expect(plan?.steps.map(step => [step.title, step.status])).toEqual([
      ['Initialiser le projet', 'completed'],
      ['Créer l’interface', 'running'],
      ['Tester le résultat', 'pending'],
    ])
    expect(executionPlanProgress(plan!)).toEqual({ completed: 1, total: 3, percent: 33 })
  })

  it('applies unnamed Bob Shell progress results to the latest checkbox snapshot', () => {
    const plan = executionPlanFromActivities([
      {
        eventType: 'tool_started',
        toolName: 'update_todo_list',
        payload: { parameters: { todos: '[-] Initialiser le projet\n[ ] Créer l’interface\n[ ] Tester le résultat' } },
      },
      {
        eventType: 'tool_finished',
        content: 'To do list updated: 3 items total.\n\nNext to do item inprogress: Créer l’interface',
        payload: { output: 'To do list updated: 3 items total.\n\nNext to do item inprogress: Créer l’interface' },
      },
    ])

    expect(plan?.steps.map(step => step.status)).toEqual(['completed', 'running', 'pending'])
  })

  it('completes stale final steps when Bob Shell finishes successfully', () => {
    const plan = executionPlanFromActivities([
      {
        eventType: 'tool_started',
        toolName: 'update_todo_list',
        payload: { parameters: { todos: [
          { content: 'Analyser', status: 'completed' },
          { content: 'Implémenter', status: 'running' },
          { content: 'Vérifier', status: 'pending' },
        ] } },
      },
      {
        eventType: 'run_finished',
        payload: { type: 'result', status: 'success' },
        receivedAt: '2026-09-08T22:00:00Z',
      },
    ])

    expect(plan?.steps.map(step => step.status)).toEqual(['completed', 'completed', 'completed'])
    expect(plan?.updatedAt).toBe('2026-09-08T22:00:00Z')
  })

  it('does not complete unfinished steps after an error', () => {
    const plan = executionPlanFromActivities([
      {
        toolName: 'update_plan',
        payload: { steps: [
          { content: 'Analyser', status: 'completed' },
          { content: 'Implémenter', status: 'running' },
        ] },
      },
      { eventType: 'error', payload: { status: 'failed' } },
    ])

    expect(plan?.steps.map(step => step.status)).toEqual(['completed', 'running'])
  })

  it.each(['plan', 'planning'])('keeps proposed implementation pending after %s finishes', mode => {
    const activities: PlanActivity[] = [
      { toolName: 'todo_write', payload: { todos: [
        { content: 'Research the design', status: 'completed' },
        { content: 'Implement after approval', status: 'pending' },
      ] } },
      { eventType: 'session_completed', payload: { status: 'success' } },
    ]
    expect(executionPlanFromActivities(activities, mode)?.steps.map(step => step.status))
      .toEqual(['completed', 'pending'])
    // Reloading the history after selecting another mode uses the recorded mode.
    activities[1].payload = { ...activities[1].payload, mode }
    expect(executionPlanFromActivities(activities, 'orchestrator')?.steps[1].status).toBe('pending')
  })

  it('parses ICA todo_write string items as a pending execution plan', () => {
    const plan = executionPlanFromActivities([{
      eventType: 'tool_started',
      toolName: 'todo_write',
      payload: {
        tool_id: 'call_ica_1',
        parameters: {
          items: ['Inspecter le workspace', 'Rédiger le plan', 'Lister les risques'],
        },
      },
    }])

    expect(plan?.steps.map(step => [step.title, step.status])).toEqual([
      ['Inspecter le workspace', 'pending'],
      ['Rédiger le plan', 'pending'],
      ['Lister les risques', 'pending'],
    ])
  })

  it('parses ICA todo_write structured todos with live step statuses', () => {
    const plan = executionPlanFromActivities([
      {
        eventType: 'tool_started',
        toolName: 'todo_write',
        payload: {
          parameters: {
            todos: [
              { id: '1', content: 'Inspecter le workspace', status: 'completed' },
              { id: '2', content: 'Rédiger le plan', status: 'in_progress' },
              { id: '3', content: 'Lister les risques', status: 'pending' },
            ],
          },
        },
      },
    ])

    expect(plan?.steps.map(step => step.status)).toEqual(['completed', 'running', 'pending'])
    expect(executionPlanProgress(plan!)).toEqual({ completed: 1, total: 3, percent: 33 })
  })
})
