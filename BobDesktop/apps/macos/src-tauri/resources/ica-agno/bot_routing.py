"""Explicit control routing ported from the validated local Bot façade."""
import re
import unicodedata

def normalized(text):
    return "".join(c for c in unicodedata.normalize("NFKD", str(text).casefold()) if not unicodedata.combining(c)).strip()

def scope_label(text):
    value = normalized(text)
    for prefix in ["dossier fictif ", "projet fictif ", "dossier ", "projet ", "fictitious project ", "project ", "case "]:
        if value.startswith(prefix):
            return value[len(prefix):].strip()
    return value

def direct_route(message):
    """Unambiguous local controls bypass probabilistic re-interpretation."""
    value = normalized(message)
    if re.match(r"^(?:memorise|oublie|corrige|cree|reprends|mets en pause|lance) (?:pas|rien)\b", value):
        return "general_question", []
    if re.match(r"^(?:memorise|retiens|remember)\b", value):
        return "change_personal_memory", ["remember"]
    if re.match(r"^oublie\b", value) and re.search(r"\b(note|preference|dossier)\b", value):
        return "change_personal_memory", ["forget"]
    if re.match(r"^corrige\b", value) and re.search(r"\b(note|preference)\b", value):
        return "change_personal_memory", ["remember"]
    if re.match(r"^cree (?:une? )?(?:veille|suivi)\b", value):
        return "create_watch", ["watch_create"]
    if re.match(r"^reprends (?:le suivi|la veille)\b", value) and not re.search(r"\b(?:ne reprends|reprends pas)\b", value):
        return "change_watch", ["watch_resume"]
    if re.match(r"^mets en pause (?:le suivi|la veille)\b", value):
        return "change_watch", ["watch_pause"]
    if re.match(r"^(?:retire|supprime) (?:le suivi|la veille)\b", value):
        return "change_watch", ["watch_remove"]
    if re.match(r"^lance\b", value) and re.search(r"\b(travaux|travail|taches?)\b", value) and not re.match(r"^lance (?:pas|rien)\b", value):
        return "start_background_work", ["launch"]
    if re.search(r"\bretire[- ](?:le|la|les) des alertes\b", value) or re.match(r"^(?:exclus|ecarte)\b", value):
        return "change_watch", ["exclude"]
    if re.match(r"^(?:retouche|eclaircis)\b", value) and re.search(r"\b(photo|image)\b", value):
        return "image_request", []
    if re.search(r"\b(dicte|dictee|dicter|transcription)\b", value) and re.search(r"incertain|pas sur|clarifier|ambigu|errone", value):
        return "clarify_uncertain_dictation", []
    if re.search(r"\bfiche\b|\bdocument connecte\b", value):
        return "read_connected_sources", []
    if re.match(r"^(?:donne[- ]moi|affiche|montre[- ]moi) les resultats\b", value):
        return "read_task_results", []
    if re.search(r"\b(?:quelle|quelles|quel|quels)\b", value) and re.search(r"\b(?:devise|preference)\b", value) and re.search(r"enregistre|memorise", value):
        return "recall_personal_memory", []
    return None, []
