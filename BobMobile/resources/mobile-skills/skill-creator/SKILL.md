---
name: skill-creator
description: Create or improve a personal Bob Mobile skill with reusable instructions and a portable SKILL.md file.
---

# Skill Creator

Turn a recurring workflow into a small, reusable personal skill for Bob Mobile. Use this for creating or improving skills, rather than answering an ordinary one-off request.

## Work from the user's need

Infer the goal, trigger, required inputs and desired output from the request. Ask a concise question only when a missing detail would change the skill. Preserve the user's intended scope and any existing instructions that still work.

Write only guidance that changes how the task should be performed: useful decision criteria, output requirements and relevant examples. Omit generic advice and unnecessary steps. Keep the skill self-contained and concise.

## Mobile format and capabilities

Read [the portable format](references/portable-format.md) before producing the file. Use a short lowercase slug with hyphens and frontmatter containing `name` and `description`.

Target the actual tools available in this conversation: text, attached images, imported text or extracted documents, the conversation's file workspace, and explicitly selected connectors. Do not assume a shell, Python, Node, a browser, Office generation, local MCP processes or access to the Mac's directories. Do not copy Desktop paths or plugin manifests into a mobile skill. A skill supplies instructions; it does not install tools or grant permissions.

## Produce a usable result

When file writing is available in Agent mode, use write_file to create `skills/<slug>/SKILL.md` in this conversation's workspace. If a file may already exist, inspect it before replacing it. The app requests approval for the exact path and content; respect denial. Re-read a successful write before reporting the file as ready.

In Ask or Plan mode, provide the complete Markdown content in the chat without claiming a file was saved. Never claim that generating a file automatically installed or enabled the skill.

To use the result, the user can copy its instructions into Skills → Create a skill. For file import, share the generated SKILL.md from the conversation's Files view, save it to Files, then choose Skills → Import a file. Only the instructions inside the imported file are installed; do not depend on unimported reference files.

## Language

Author the reusable SKILL.md in English. Include a Language section telling the resulting skill to write its complete output in the invoking user's language, unless the user requests otherwise. Explain the result to the user in their language.
