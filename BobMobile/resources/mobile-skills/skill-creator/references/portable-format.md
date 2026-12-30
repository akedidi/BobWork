# Portable mobile skill

A mobile skill is a set of instructions. It does not add executable tools.

Use this shape, replacing the example with the requested workflow:

```markdown
---
name: weekly-summary
description: Turn weekly notes into progress, blockers and next actions for a project update.
---

# Weekly Summary

Use the supplied notes to separate completed work, current blockers and next actions. Preserve concrete dates and owners when provided. Do not infer an owner or deadline from silence.

Keep the update suitable for its requested audience. Identify unresolved conflicts in the notes instead of choosing an unsupported version.

## Language

Write the complete output in the invoking user's language unless they request otherwise.
```

The name should be concise. The description explains when to use the skill. The body should contain the actual reusable instructions and stay within the mobile import limit of 24,000 characters. Do not include credentials, local Desktop paths, plugin manifests or references to files that will not be imported.

A SKILL.md import creates a personal skill with a fresh identifier. It leaves existing skills intact. To update an existing personal skill, use its editor in Extensions instead of assuming an import overwrites it.
