from typing import Literal
from pydantic import BaseModel, Field, model_validator


class Change(BaseModel):
    key: str = Field(description="Nom simple d'un critère utilisateur existant ou nouveau, par exemple zone. Jamais exclusions, cron, enabled ou un champ interne.")
    value: str


class Job(BaseModel):
    title: str
    brief: str


class Operation(BaseModel):
    kind: Literal["remember", "forget", "watch_create", "watch_update", "watch_pause", "watch_resume", "exclude", "unexclude", "launch"]
    target_id: str | None = None
    name: str = ""
    scope: str = ""
    text: str = ""
    memory_mode: Literal["add", "replace"] = "add"
    entity_id: str = ""
    changes: list[Change] = Field(default_factory=list)
    cron: str | None = None
    timezone: str | None = None
    enabled: bool | None = None
    jobs: list[Job] = Field(default_factory=list)

    @model_validator(mode="after")
    def valid_operation(self):
        if self.kind in ("watch_create", "watch_update"):
            if any(p.key.removeprefix("constraints.") in {"exclusions", "exclusion", "cron", "timezone", "enabled", "schedule_id", "instruction"} for p in self.changes):
                raise ValueError("Pour retirer un élément utilise kind=exclude, target_id du suivi, entity_id de l'élément et text pour le motif. Les champs internes ne sont pas des critères modifiables.")
        if self.kind in ("exclude", "unexclude") and not self.entity_id:
            raise ValueError("exclude/unexclude exige entity_id exact de l'élément à retirer ou réintégrer.")
        return self


class Plan(BaseModel):
    operations: list[Operation] = Field(default_factory=list)
    scopes: list[str] = Field(default_factory=list)
    read: Literal["sources", "history", "tasks", "memory", "findings", "state", "general"] = "general"
    query: str = ""
    clarification: str = ""


class Observation(BaseModel):
    entity_id: str
    title: str = Field(max_length=250)
    summary: str = Field(max_length=900)
    evidence_lines: list[int] = Field(min_length=1, max_length=12)
    price: float | None = Field(alias="sale_price", description="Prix de vente exact d'un bien ou article. Null pour un emploi, un salaire, une fourchette ou une estimation.")
    currency: str | None
    expires_on: str | None
    unavailable: bool = False
    uncertainty: str = Field(max_length=500)


class Observations(BaseModel):
    records: list[Observation]


class Decision(BaseModel):
    entity_id: str
    eligible: bool
    reason: str


class Decisions(BaseModel):
    decisions: list[Decision]


class Answer(BaseModel):
    text: str
    sources: list[str] = Field(default_factory=list)


class Audit(BaseModel):
    claims_mutation_completed: bool
    claims_sources_missing: bool = False
    fabricated_claims: list[str] = Field(default_factory=list, description="Citations exactes d'ajouts factuels concrets non étayés : nombres, dates, coordonnées, statuts ou garanties futures. Une expression d'incertitude n'est pas un ajout factuel.")
    fails_to_answer: bool = False
    reason: str = ""

    @property
    def unsupported_factual_claim(self):
        return bool(self.fabricated_claims)


class ActionAuthorization(BaseModel):
    decision: Literal["execute", "read_only"]
    read_hint: Literal["sources", "history", "tasks", "memory", "findings", "state", "general"] = "general"
    reason: str


class Route(BaseModel):
    intent: Literal["general_question", "read_connected_sources", "recall_personal_memory", "retrieve_conversation", "read_task_results", "read_published_alerts", "read_watch_state", "change_personal_memory", "create_watch", "change_watch", "start_background_work", "image_request", "clarify_uncertain_dictation"]


class ReadQuery(BaseModel):
    scopes: list[str] = Field(default_factory=list)
    query: str = ""


class MemoryChange(BaseModel):
    kind: Literal["remember", "forget"]
    target_id: str | None = None
    scope: str
    text: str = ""
    memory_mode: Literal["add", "replace"] = "add"


class MemoryChanges(BaseModel):
    operations: list[MemoryChange] = Field(min_length=1, max_length=5)


class WatchCreation(BaseModel):
    name: str
    text: str
    changes: list[Change] = Field(default_factory=list)
    cron: str | None = None
    timezone: str = "Europe/Paris"
    enabled: bool


class WatchChange(BaseModel):
    kind: Literal["watch_update", "watch_pause", "watch_resume", "watch_remove", "exclude", "unexclude"]
    target_id: str
    text: str = ""
    changes: list[Change] = Field(default_factory=list)
    entity_id: str = ""
    cron: str | None = None
    timezone: str | None = None
    enabled: bool | None = None


class WatchChanges(BaseModel):
    operations: list[WatchChange] = Field(min_length=1, max_length=5)


class StartJobs(BaseModel):
    jobs: list[Job] = Field(min_length=1, max_length=5)


class SourceBinding(BaseModel):
    target_id: str
    path: str
