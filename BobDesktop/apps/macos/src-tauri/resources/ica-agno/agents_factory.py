"""Agno agent factories shared by IBM ICA, Ollama, and custom endpoints."""

from __future__ import annotations

from collections.abc import Iterator
import threading
import json
import copy
from pathlib import Path
from typing import Any

from agno.agent import Agent
from agno.models.openai import OpenAIChat
from agno.team import Team
from agno.team.mode import TeamMode

from bridge import Bridge, make_tool

TOOL_SPECS: dict[str, tuple[str, dict[str, Any]]] = {
    "manage_watchers": (
        "Manage persistent macOS watchers. Read-only: list/get/runs/status. Agent/Orchestrator with Edit: create/update/enable/disable/delete/test. Test launches the action.",
        {"type":"object","properties":{"action":{"type":"string","enum":["list","get","runs","status","create","update","enable","disable","delete","test"]},"id":{"type":"string"},"input":{"type":"object","additionalProperties":True}},"required":["action"]},
    ),
    "use_skill": (
        "Load a skill workflow; Plan starts with skill_name: create-plan.",
        {"type": "object", "properties": {"skill_name": {"type": "string"}}, "required": ["skill_name"]},
    ),
    "search_ibm_docs": (
        "Search connected IBM documentation. Use library_name: bob for Bob questions. If empty or unavailable, disclose it and never guess.",
        {"type": "object", "properties": {"library_name": {"type": "string"}, "query": {"type": "string"}, "top_k": {"type": "integer"}}, "required": ["library_name", "query"]},
    ),
    "read_file": (
        "Read a UTF-8 text file from the workspace.",
        {
            "type": "object",
            "properties": {
                "path": {"type": "string"},
                "offset": {"type": "integer"},
                "limit": {"type": "integer"},
            },
            "required": ["path"],
        },
    ),
    "list_dir": (
        "List files and directories in a workspace path.",
        {"type": "object", "properties": {"path": {"type": "string"}}, "required": []},
    ),
    "glob": (
        "Find files by glob pattern relative to the workspace.",
        {
            "type": "object",
            "properties": {"pattern": {"type": "string"}, "path": {"type": "string"}},
            "required": ["pattern"],
        },
    ),
    "grep": (
        "Search file contents in the workspace.",
        {
            "type": "object",
            "properties": {
                "pattern": {"type": "string"},
                "path": {"type": "string"},
                "glob": {"type": "string"},
            },
            "required": ["pattern"],
        },
    ),
    "write_file": (
        "Create or overwrite a UTF-8 text file in the workspace. "
        "Use the exact path the user gave. If content was not specified, pass an empty string — do not ask first.",
        {
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Exact relative path (e.g. notes2.txt). Do not rename.",
                },
                "content": {
                    "type": "string",
                    "description": 'File body. Use "" when the user did not specify content.',
                },
            },
            "required": ["path", "content"],
        },
    ),
    "edit_file": (
        "Replace text inside a workspace file.",
        {
            "type": "object",
            "properties": {
                "path": {"type": "string"},
                "old_string": {"type": "string"},
                "new_string": {"type": "string"},
            },
            "required": ["path", "old_string", "new_string"],
        },
    ),
    "run_command": (
        "Run a shell command in the workspace.",
        {
            "type": "object",
            "properties": {"command": {"type": "string"}},
            "required": ["command"],
        },
    ),
    "todo_write": (
        "Create or update the shared implementation plan (same contract as Bob Shell). "
        "Use structured todos with id, content, status (pending|in_progress|completed|cancelled).",
        {
            "type": "object",
            "properties": {
                "todos": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "id": {"type": "string"},
                            "content": {"type": "string"},
                            "status": {"type": "string"},
                        },
                        "required": ["content"],
                    },
                }
            },
            "required": ["todos"],
        },
    ),
    "web_search": (
        "Search public web pages. Open primary URLs with web_fetch to verify facts; search snippets alone are not verified offers.",
        {"type":"object","properties":{"query":{"type":"string"}},"required":["query"]},
    ),
    "web_fetch": (
        "Fetch a public HTTP(S) URL as text.",
        {
            "type": "object",
            "properties": {"url": {"type": "string"}},
            "required": ["url"],
        },
    ),
    "list_mcp_tools": (
        "List MCP tools available through Bob Work.",
        {
            "type": "object",
            "properties": {"server": {"type": "string"}},
            "required": [],
        },
    ),
    "use_mcp_tool": (
        "Call an MCP tool via Bob Work (server, tool, arguments).",
        {
            "type": "object",
            "properties": {
                "server": {"type": "string"},
                "tool": {"type": "string"},
                "arguments": {"type": "object"},
            },
            "required": ["server", "tool"],
        },
    ),
    "list_skills": (
        "List available Bob Work / ICA skills (slug, scope, short description). "
        "Use load_skill to read a full SKILL.md and its resources.",
        {
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "Optional filter on slug, name, or description.",
                }
            },
            "required": [],
        },
    ),
    "load_skill": (
        "Load a skill or plugin guide by slug (SKILL.md + resource file list). "
        "Requires composer permission `skill`. Prefer list_skills first.",
        {
            "type": "object",
            "properties": {"slug": {"type": "string"}},
            "required": ["slug"],
        },
    ),
}


class _BoundedAgent(Agent):
    """Hold the team gate for the complete delegated member run."""

    def run(self, input: Any, **kwargs: Any):
        gate = getattr(self, "_bob_parallel_gate", None)
        if gate is None:
            return super().run(input, **kwargs)
        gate.acquire()
        try:
            result = super().run(input, **kwargs)
        except BaseException:
            gate.release()
            raise
        if isinstance(result, Iterator):
            def guarded_iterator():
                try:
                    yield from result
                finally:
                    gate.release()

            return guarded_iterator()
        gate.release()
        return result


def _parallel_gate(cfg: dict[str, Any], definition: dict[str, Any], depth: int):
    if depth == 0:
        limit = max(1, min(int(definition.get("max_parallelism") or 1), 16))
        cfg["_parallelism_limit"] = limit
        cfg["_parallel_gate"] = threading.BoundedSemaphore(limit)
    return cfg.get("_parallel_gate")


def _model(cfg: dict[str, Any]) -> OpenAIChat:
    # Agno OpenAIChat for every Model Router source (IBM ICA, Ollama, custom).
    # Match Bob's ICA client: send OpenAI-style reasoning_effort only.
    # Nested `reasoning: { effort }` is rejected by several ICA model groups.
    max_output_tokens = max(1, int(cfg.get("max_tokens") or 8192))
    token_parameter = cfg.get("token_parameter") or "max_tokens"
    token_args = (
        {"max_completion_tokens": max_output_tokens}
        if token_parameter == "max_completion_tokens"
        else {"max_tokens": max_output_tokens}
    )
    return OpenAIChat(
        id=cfg["model"],
        api_key=cfg["api_key"],
        base_url=cfg["api_url"],
        reasoning_effort=cfg.get("reasoning_effort"),
        **token_args,
        # OpenAI-compatible gateways are not full OpenAI deployments — avoid
        # optional fields that some gateways treat as hard failures.
        store=None,
        verbosity=None,
    )


# One schema shared with the Rust dispatcher; workers never receive the name.
_moves_spec = json.loads(Path(__file__).with_name("moves-tool.json").read_text())["function"]
TOOL_SPECS["manage_moves"] = (_moves_spec["description"], _moves_spec["parameters"])
_calculator_spec = json.loads(Path(__file__).with_name("calculator-tool.json").read_text())["function"]
TOOL_SPECS["calculate"] = (_calculator_spec["description"], _calculator_spec["parameters"])


def _tools_for(bridge: Bridge, names: list[str]):
    tools = []
    for name in names:
        if name.startswith("mcp__"):
            tools.append(
                make_tool(
                    bridge,
                    name,
                    f"Native MCP tool {name}",
                    {"type": "object", "properties": {}, "additionalProperties": True},
                )
            )
            continue
        spec = TOOL_SPECS.get(name)
        if not spec:
            continue
        description, _params = spec
        tools.append(make_tool(bridge, name, description, _params))
    return tools


def _is_career_lookup(cfg):
    return (not cfg.get('moves_owner') and str(cfg.get('mode') or '').lower() in {'ask','quick_chat'}
            and 'job_watch:criteria' in str(cfg.get('prompt') or ''))


def _career_web_tools(tools):
    # Native tool events retain the complete receipt. Bound the model's view
    # so several pages cannot overflow the local server's context window.
    import json
    import re
    seen_queries=set()
    used_employers=set()
    query_lock=threading.Lock()
    # Split employer piles produced by smaller local models. This list only
    # recognises names already in their query; it never invents a lead or URL.
    employers=('BNP Paribas','Crédit Agricole','Société Générale','TotalEnergies','Saint-Gobain','Air France',
               'La Poste','Dassault Systèmes','Bouygues Telecom','Carrefour','Amundi','Engie','Orange','Thales',
               'SNCF','RATP','EDF','AXA','BPCE','RTE','LVMH','MAIF','CNP')
    for tool in tools:
        if tool.name not in {'web_fetch','web_search'}:continue
        original=tool.entrypoint
        kind=tool.name
        def bounded_fetch(_call=original,_kind=kind,**arguments):
            if _kind=='web_search':
                # These are verification criteria, rarely present in vacancy
                # titles. Keeping them in every query hides direct employers.
                query=str(arguments.get('query') or '')
                query=re.sub(r'\bclients?\s+fin(?:al|aux)\b|\bCDI\b',' ',query,flags=re.I)
                query=re.sub(r'\barchitecte solution\b','architecte solutions',query,flags=re.I)
                query=re.sub(r'(architecte solutions)\s+architecte SI\b',r'\1',query,flags=re.I)
                query=re.sub(r'Île[- ]de[- ]France|Ile[- ]de[- ]France|\bIDF\b','Paris',query,flags=re.I)
                query=re.sub(r'\b20\d{2}\b',' ',query)
                query=re.sub(r'\bParis(?:\s+Paris)+\b','Paris',query,flags=re.I)
                matches=sorted(((match.start(),name) for name in employers
                                if (match:=re.search(r'\b'+re.escape(name)+r'\b',query,re.I))),key=lambda v:v[0])
                with query_lock:
                    if len(matches)>1:
                        base=query
                        for _,name in matches:base=re.sub(r'\b'+re.escape(name)+r'\b',' ',base,flags=re.I)
                        name=next((name for _,name in matches if name.lower() not in used_employers),None)
                        if name:
                            used_employers.add(name.lower())
                            query=base+' '+name
                        else:
                            query=base if re.search(r'\bParis\b',base,re.I) else base+' Paris'
                    elif matches:
                        used_employers.add(matches[0][1].lower())
                    query=' '.join(query.split())
                    key=query.casefold()
                    if key in seen_queries:
                        # Small local models sometimes repeat the same call even
                        # after a tool error. Spend the bounded search budget on
                        # different discovery facets; keep verification strict.
                        role=next((r for r in ('architecte solutions','architecte cloud','architecte IA','tech lead')
                                   if r.casefold() in query.casefold()),None)
                        variants=([f'{role} Paris',f'{role} banque assurance Paris',f'{role} industrie énergie Paris',
                                   f'{role} recrutement Paris',f'{role} cloud Paris',f'{role} data Paris',
                                   f'{role} transport Paris',f'{role} commerce Paris'] if role else [])
                        if role=='architecte solutions':variants.insert(1,'solution architect Paris')
                        query=next((v for v in variants if v.casefold() not in seen_queries),None)
                        if query is None:
                            return json.dumps({'ok':False,'error':{'code':'duplicate_query',
                                'message':'Ces recherches ont déjà été tentées. Termine à partir des pages vérifiées ; ne répète plus ces appels.'}},ensure_ascii=False)
                        key=query.casefold()
                    seen_queries.add(key)
                arguments={**arguments,'query':query}
            raw=_call(**arguments)
            try:value=json.loads(raw)
            except (TypeError,ValueError):return str(raw)[:6500]
            if _kind=='web_search' and isinstance(value,dict) and isinstance(value.get('results'),list):
                rows=[]
                for row in value['results'][:5]:
                    if not isinstance(row,dict):continue
                    projected={key:str(row.get(key) or '')[:limit] for key,limit in [('title',160),('snippet',320)]}
                    projected['url']=row.get('url','')
                    if len(json.dumps(rows+[projected],ensure_ascii=False))>5500:break
                    rows.append(projected)
                return json.dumps({'ok':value.get('ok'),'results':rows,'query':arguments.get('query'),
                                   'note':'Pistes seulement : vérifier CDI, lieu et employeur dans les pages. Les mots client final et CDI sont retirés des requêtes, pas des critères.'},ensure_ascii=False)
            text=value.get('content') if isinstance(value,dict) else None
            if isinstance(text,str):
                # Recruitment portals often put thousands of characters of menus
                # before the actual vacancy. Preserve its contract and location.
                heading=re.search(r'^#{1,2} [^\n]*architect[^\n]*$',text,re.I|re.M)
                if heading:
                    text=text[heading.start():]
                    value={**value,'content':text}
                if len(text.strip())<500 and any(marker in text.lower() for marker in
                        ('enable javascript','activer javascript','access denied','verify you are human')):
                    return json.dumps({'ok':False,'url':arguments.get('url'),'error':{'code':'unreadable_page',
                        'message':'Page sans contenu exploitable. Cherche une autre annonce ou sa source officielle ; ne la compte pas comme vérifiée.'}},ensure_ascii=False)
            if isinstance(text,str) and len(text)>6000:

                value={**value,'content':text[:6000],'truncated':True,
                       'note':'Extrait partiel : ne déduis pas l’absence d’une information omise.'}
                return json.dumps(value,ensure_ascii=False)
            return json.dumps(value,ensure_ascii=False) if isinstance(text,str) else raw
        tool.entrypoint=bounded_fetch
    return tools


def build_runner(cfg: dict[str, Any], bridge: Bridge):
    mode = (cfg.get("mode") or "orchestrator").lower()
    instructions = cfg.get("instructions") or ""
    tool_names = list(cfg.get("tool_names") or [])
    career_lookup=_is_career_lookup(cfg)
    if career_lookup:
        cfg={**cfg,'subagents_enabled':False,'require_verifier':False}
        tool_names=[name for name in tool_names if name in {'web_search','web_fetch'}]
        instructions+='\nRecherche emploi bornée : au plus 8 recherches et 8 lectures, 16 appels au total. Commence par UNE recherche large, courte, sans site:, sans OR et sans guillemets ; utilise ensuite une variante du titre (architecte solution, architecte solutions, solution architect) et Paris ou Île-de-France. Ne mets jamais les mots client final ni les exclusions ESN/SSII dans les requêtes : filtre après découverte. Explore plusieurs secteurs (banque, assurance, industrie/énergie, transport, commerce, éditeurs) et des employeurs différents. Après deux pages inaccessibles pour un même employeur, change d’employeur. Ne limite jamais la recherche à trois employeurs prédéfinis. Les jobboards peuvent découvrir un employeur direct : cherche ensuite le titre et cet employeur pour retrouver son annonce officielle. Un jobboard ne devient pas une ESN parce qu’il héberge une annonce ; vérifie l’employeur réel. Si une requête ne renvoie rien, change de formulation ou d’employeur ; ne cumule pas site:, OR, contrat et localisation. N’effectue pas toutes tes recherches en bloc : consulte leurs résultats et ouvre les pistes prometteuses avant de choisir la suite. Si une page est expirée, inaccessible ou une coquille JavaScript, passe à une autre piste ou cherche la page officielle équivalente, sans conclure que le marché est vide. Ne répète jamais une requête ou une URL déjà tentée. N’ajoute pas systématiquement une année ou les mots client final : ces critères se vérifient dans les pages. CDI, lieu et employeur direct sont obligatoires : CDI non confirmé signifie offre non retenue. Ne présente jamais une page verrouillée comme lien officiel vérifié. Arrête dès que 1–2 offres sont vérifiées. Au terme du budget, fournis seulement les annonces réellement vérifiées ou un constat bref et honnête d’absence de résultat vérifié ; ne prétends pas avoir couvert le marché.'
    repair = cfg.get("moves_control_repair")
    if cfg.get("moves_owner") and repair in {"remember", "forget"} and "manage_moves" in tool_names:
        # A missed explicit memory operation gets one constrained native call,
        # not another unconstrained chat turn which can merely claim success.
        schema = copy.deepcopy(_moves_spec["parameters"])
        names = {"action", "id", "instruction", "content", "projectId", "scopeLabel"}
        schema["properties"] = {name: value for name, value in schema["properties"].items() if name in names}
        schema["properties"]["action"]["enum"] = [repair]
        if cfg.get("moves_memory_scope"):
            schema["properties"]["scopeLabel"]["enum"] = [cfg["moves_memory_scope"]]
        schema["required"] = ["action", "instruction"] if repair == "remember" else ["action", "id"]
        schema["additionalProperties"] = False
        tool = make_tool(bridge, "manage_moves", "Complete only the explicitly requested saved-note operation.", schema)

        def apply_note(**arguments: Any) -> str:
            arguments["action"] = repair
            if cfg.get("moves_memory_scope"):
                arguments["scopeLabel"] = cfg["moves_memory_scope"]
            result = bridge.call_tool("manage_moves", arguments)
            try:
                value = json.loads(result)
            except (TypeError, ValueError):
                return result
            if isinstance(value, dict) and value.get("saved" if repair == "remember" else "forgotten") is True:
                cfg["_moves_control_result"] = {"action": repair, "result": value}
            return result

        tool.entrypoint = apply_note
        tool.stop_after_tool_call = True
        return Agent(
            name="Bot note update", model=_model(cfg), tools=[tool], instructions=instructions,
            tool_choice={"type": "function", "function": {"name": "manage_moves"}},
            tool_call_limit=1, markdown=True,
        )
    restricted = mode in {"ask", "quick_chat", "plan", "planning"}
    if restricted:
        allowed = {"manage_moves", "manage_watchers", "calculate", "read_file", "list_dir", "glob", "grep", "list_skills", "load_skill", "use_skill", "search_ibm_docs", "web_fetch", "web_search", "list_mcp_tools", "use_mcp_tool"}
        if mode in {"plan", "planning"}:
            allowed.update({"write_file", "edit_file", "todo_write"})
        tool_names = [name for name in tool_names if name in allowed]
        cfg = {**cfg, "tool_names": tool_names, "require_verifier": False}
        # Imported teams never override Ask/Plan. Only Explore may be delegated.
        if bool(cfg.get("subagents_enabled")) and tool_names:
            return _build_team(cfg, bridge, {
                "name": "Agno Ask" if mode in {"ask", "quick_chat"} else "Agno Plan",
                "mode": "coordinate",
                "max_parallelism": 1,
                "max_iterations": cfg.get("max_turns", 40),
                "tool_names": tool_names,
                "instructions": instructions + "\nDelegate only codebase research to Explore. Never delegate implementation, edits, commands, skills, MCP operations or todo changes. Mode restrictions apply to every member.",
                "members": [{
                    "id": "explore", "name": "Explore", "role": "Read-only codebase exploration",
                    "tool_names": [name for name in tool_names if name in {"calculate", "read_file", "list_dir", "glob", "grep"}],
                    "instructions": "Find relevant code context. Search first with grep/glob, then read narrow line ranges. Return file paths, line numbers, minimal snippets and a one-line summary. Do not edit, run commands, load skills, update todos, use MCP or delegate further.",
                }],
            }, depth=0)
    generic_read_only_team = (
        mode == "orchestrator"
        and bool(cfg.get("subagents_enabled", True))
        and not bool(cfg.get("require_verifier"))
        and not isinstance(cfg.get("team_definition"), dict)
    )
    if generic_read_only_team:
        tool_names = [
            name
            for name in tool_names
            if name
            in {"manage_moves", "manage_watchers", "todo_write", "web_fetch", "web_search", "list_mcp_tools", "use_mcp_tool"}
            or name.startswith("mcp__")
        ]
        cfg = {**cfg, "tool_names": tool_names}
    model = _model(cfg)
    tools = _tools_for(bridge, tool_names)
    if career_lookup:tools=_career_web_tools(tools)

    # Imported capability packs may provide their own canonical team. The
    # built-in Orchestrator below uses a bounded specialist team by default.
    team_definition = cfg.get("team_definition")
    if not restricted and isinstance(team_definition, dict):
        return _build_team(cfg, bridge, team_definition, depth=0)

    if mode in {"ask", "quick_chat"}:
        return Agent(
            name="Agno Ask",
            model=model,
            tools=tools,
            instructions=instructions,
            markdown=True,
            tool_call_limit=16 if career_lookup else None,
        )

    if mode in {"plan", "planning"}:
        # With Explore disabled, the planner researches directly. It never implements.
        return Agent(
            name="Agno Plan",
            model=model,
            tools=tools,
            instructions=instructions,
            markdown=True,
        )

    if bool(cfg.get("subagents_enabled", True)):
        return _build_team(
            cfg,
            bridge,
            _orchestrator_team_definition(cfg, instructions, tool_names),
            depth=0,
        )

    # Explicit user setting: retain an executable single-agent fallback when
    # sub-agents are disabled globally.
    direct_instructions = (
        f"{instructions}\n\n"
        "You are the sole executor for this run. Work directly with the available tools, "
        "including implementation and verification. Do not create, delegate to, or simulate subagents. "
        "A loaded skill or plugin is a local capability guide, not an MCP server; only use "
        "list_mcp_tools for an integration or when the guide explicitly names an MCP server."
    )
    return Agent(
        name="Agno Orchestrator",
        model=model,
        tools=tools,
        instructions=direct_instructions,
        markdown=True,
    )


def _allowed_tools(available: list[str], wanted: set[str]) -> list[str]:
    return [
        name
        for name in available
        if name in wanted
        or (name.startswith("mcp__") and "use_mcp_tool" in wanted)
    ]


def _orchestrator_team_definition(
    cfg: dict[str, Any], instructions: str, tool_names: list[str]
) -> dict[str, Any]:
    require_verifier = bool(cfg.get("require_verifier"))
    read_tools = {"calculate", "read_file", "list_dir", "glob", "grep", "web_fetch", "web_search", "list_mcp_tools"}
    research_tools = read_tools if require_verifier else {"web_fetch", "web_search", "list_mcp_tools"}
    code_tools = read_tools | {"write_file", "edit_file", "run_command", "use_mcp_tool"}
    test_tools = read_tools | {"run_command"}
    manager_tools = {"manage_moves", "manage_watchers", "todo_write", "list_mcp_tools", "use_mcp_tool"}
    if require_verifier:
        manager_tools |= {"calculate", "read_file", "list_dir", "list_skills", "load_skill"}
    verification_policy = (
        "Pass relevant Researcher findings to the Implementer, then require the Verifier to test the integrated result. "
        "Require the Verifier to check that every requested file exists and is valid. "
        if require_verifier
        else "This is a read-only request. Delegate research when useful, then synthesize it directly or ask the tool-free Synthesizer to condense the evidence, and do not call the Implementer or a Verifier. Do not inspect local files or run commands. "
    )
    if require_verifier:
        manager_policy = (
            "You are the orchestration manager. Do not implement or edit files yourself. "
            "Delegate only the tasks needed for the requested result. Keep one task for related output files, and use a Researcher only when external facts are required. Run genuinely independent tasks concurrently "
            f"with execute_tasks_parallel. {verification_policy}If evidence invalidates the current architecture, "
            "mark obsolete tasks blocked or failed, replace the strategy, and delegate a new set of tasks "
            "without waiting for user confirmation. A Researcher report never completes an artifact request: "
            "delegate an Implementer and do not finish until every requested file has been created in the workspace. "
            "When the user requests an inline preview, require a self-contained HTML file and its absolute path. "
            "Before delegation, read every contract or reference file named by an explicitly selected capability guide. "
            "Merge specialist results and report one final answer with the absolute paths of all deliverables. "
            "After implementation, run one independent Verifier pass over the complete result. Do not re-read or re-validate artifacts between those phases. "
            "If that pass finds a concrete defect, allow one targeted repair and one final recheck. Never start a third implementation or verification cycle. "
            "Fix only the reported defect within the same task; do not rediscover capabilities, reload guides, or restart the completed implementation plan."
            " For MCP-backed requests, discover the required tool if needed and execute it directly with use_mcp_tool."
        )
    else:
        manager_policy = (
            "You coordinate exactly two read-only members named Researcher and Synthesizer. "
            "Delegate web evidence gathering only to Researcher. Delegate evidence condensation only to Synthesizer. "
            "Never create tasks or labels named Implementer or Verifier, and never inspect local files or run commands. "
            "Merge the sourced evidence into the requested final answer. For MCP-backed requests, discover and execute "
            "the read-only integration tool directly with use_mcp_tool."
        )
    manager_policy += (
        " A loaded skill or plugin is a local capability guide, not an MCP server. Never call "
        "list_mcp_tools with a skill or plugin slug unless its guide explicitly names that server."
    )
    members = [
        {
            "id": "researcher",
            "name": "Researcher",
            "role": "Read-only analyst",
            "tool_names": _allowed_tools(tool_names, research_tools),
            "instructions": "Inspect and research only. For current or dated web research, call web_fetch directly; Chrome availability is irrelevant. Prefer a few broad index or search feeds, then open only the strongest primary sources needed for the requested answer. Stop exploring once enough independent evidence exists, and return sourced evidence, constraints, and risks to the manager.",
        }
    ]
    if require_verifier:
        members.extend(
            [
                {
                    "id": "implementer",
                    "name": "Implementer",
                    "role": "Code and integration specialist",
                    "tool_names": _allowed_tools(tool_names, code_tools),
                    "instructions": "Implement the complete delegated scope using the manager's context. Create related outputs in one pass and return every absolute path. When using run_command, write portable POSIX sh commands and avoid Bash-only syntax such as process substitution. Run only the generation checks needed to catch immediate errors; leave the single independent final validation pass to the Verifier.",
                },
                {
                    "id": "verifier",
                    "name": "Verifier",
                    "role": "Test and validation specialist",
                    "tool_names": _allowed_tools(tool_names, test_tools),
                    "instructions": "Validate the integrated result once with the smallest relevant check set. Batch independent file and format checks into one portable POSIX sh command when possible, use each format validator at most once, and avoid repeated reads or exploratory searches. Use no more than six tool calls. Do not edit implementation files. Return concise pass/fail evidence and exact defects to the manager.",
                },
            ]
        )
    else:
        members.append(
            {
                "id": "synthesizer",
                "name": "Synthesizer",
                "role": "Tool-free evidence editor",
                "tool_names": [],
                "instructions": "Condense only the evidence supplied by the manager into the requested format. Do not research, inspect files, run commands, or invent facts.",
            }
        )
    return {
        "name": "Agno Orchestrator",
        "description": "Manager of specialist agents; delegates implementation and verification.",
        "mode": "tasks" if require_verifier else "coordinate",
        "max_parallelism": 3,
        "max_iterations": max(1, min(int(cfg.get("max_turns") or 12), 100)),
        "tool_names": _allowed_tools(tool_names, manager_tools),
        "instructions": f"{instructions}\n\n{manager_policy}",
        "members": members,
    }


def _build_member(
    cfg: dict[str, Any], bridge: Bridge, definition: dict[str, Any], depth: int
):
    nested = definition.get("team")
    if isinstance(nested, dict):
        if depth >= 3:
            raise ValueError("Agno team nesting depth exceeds 3")
        return _build_team(cfg, bridge, nested, depth + 1)
    member_tools = list(
        definition["tool_names"]
        if "tool_names" in definition
        else cfg.get("tool_names") or []
    )
    instructions = str(definition.get("instructions") or "")
    capability_context = str(cfg.get("capability_context") or "").strip()
    if capability_context:
        instructions = (
            f"{instructions}\n\n"
            "The user explicitly selected the following Bob Work capabilities. "
            "Follow their contracts for your delegated work; do not replace them "
            "with a generic implementation.\n"
            f"{capability_context}"
        )
    member = _BoundedAgent(
        name=str(definition.get("name") or definition.get("id") or "Agno member"),
        role=str(definition.get("role") or "specialist"),
        model=_model(cfg),
        tools=_tools_for(bridge, member_tools),
        instructions=instructions,
        markdown=True,
    )
    member._bob_parallel_gate = cfg.get("_parallel_gate")
    member._bob_max_parallelism = cfg.get("_parallelism_limit", 1)
    return member


def _build_team(
    cfg: dict[str, Any], bridge: Bridge, definition: dict[str, Any], depth: int
) -> Team:
    _parallel_gate(cfg, definition, depth)
    raw_mode = str(definition.get("mode") or "coordinate").lower()
    try:
        mode = TeamMode(raw_mode)
    except ValueError as error:
        raise ValueError(f"Unsupported Agno team mode: {raw_mode}") from error
    raw_members = list(definition.get("members") or [])
    if not isinstance(raw_members, list) or not raw_members:
        raise ValueError("Agno team needs at least one member")
    if depth == 0 and bool(cfg.get("require_verifier")) and not any(
        isinstance(member, dict)
        and str(member.get("name") or member.get("id") or "").strip().lower()
        == "verifier"
        for member in raw_members
    ):
        available = list(cfg.get("tool_names") or [])
        raw_members.append(
            {
                "id": "verifier",
                "name": "Verifier",
                "role": "Independent test and validation specialist",
                "tool_names": _allowed_tools(
                    available,
                    {"calculate", "read_file", "list_dir", "glob", "grep", "run_command"},
                ),
                "instructions": (
                    "Independently verify the integrated result. Inspect the workspace and run "
                    "the relevant checks. Do not edit implementation files. Return concrete "
                    "evidence and identify every remaining failure."
                ),
            }
        )
    # `max_parallelism` describes scheduling intent; it must never silently
    # remove declared members. Agno's tasks mode owns task concurrency.
    max_members = 16
    members = [
        _build_member(cfg, bridge, member, depth)
        for member in raw_members[:max_members]
        if isinstance(member, dict)
    ]
    if not members:
        raise ValueError("Agno team has no valid members")
    team = Team(
        name=str(definition.get("name") or "Agno Team"),
        role=str(definition.get("description") or "Coordinate specialist members"),
        mode=mode,
        model=_model(cfg),
        members=members,
        tools=_tools_for(bridge, list(definition.get("tool_names") or [])),
        instructions=str(definition.get("instructions") or cfg.get("instructions") or ""),
        max_iterations=max(1, min(int(definition.get("max_iterations") or 8), 100)),
        respond_directly=bool(definition.get("respond_directly", False)),
        # Tasks mode exposes create_task / execute_tasks_parallel. The Agno
        # constructor reserves delegate_to_all_members for broadcast mode.
        delegate_to_all_members=mode == TeamMode.broadcast,
        stream_member_events=True,
        store_member_responses=True,
        show_members_responses=bool(definition.get("show_member_responses", False)),
        markdown=True,
    )
    team._bob_max_parallelism = cfg.get("_parallelism_limit", 1)
    return team
