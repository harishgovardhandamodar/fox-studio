#!/usr/bin/env python3
"""Research-council deliberation (chair + 4 seats) on local Ollama models.

Mirrors the research-council extension topology: chair frames, seats
deliberate in order (each sees prior seats), chair synthesizes.
Models substituted to locally installed ones (workflow pins
qwen2.5-32b-instruct, not installed): chair=qwen3.6:35b-mlx, seats=llama3.1:8b.
"""
import json, urllib.request, sys, os

OLLAMA = "http://127.0.0.1:11434/api/chat"
import tempfile
OUT = os.path.join(tempfile.gettempdir(), "council_outputs.json")
TOPIC = ("How AI influences cryptographic keys: a deep analysis covering "
         "(1) AI/LLM-assisted key generation and randomness quality, "
         "(2) AI-driven cryptanalysis and key discovery (including ML on lattices/side-channels), "
         "(3) risks of keys leaking into, or being exposed through, AI systems and agents, "
         "(4) AI in key lifecycle management (storage, rotation, signing, revocation), and "
         "(5) implications for the post-quantum cryptography transition.")

def chat(model, system, user, timeout=600):
    body = json.dumps({"model": model, "stream": False,
                       "messages": [{"role": "system", "content": system},
                                    {"role": "user", "content": user}],
                       "options": {"temperature": 0.4, "num_predict": 1400}}).encode()
    r = urllib.request.Request(OLLAMA, data=body, headers={"content-type": "application/json"}, method="POST")
    with urllib.request.urlopen(r, timeout=timeout) as resp:
        d = json.loads(resp.read().decode())
    return d["message"]["content"].strip()

results = {}
def save():
    json.dump(results, open(OUT, "w"), indent=2)

def run(key, model, system, user):
    print(f"=== {key} ({model}) ===", flush=True)
    txt = chat(model, system, user)
    results[key] = txt
    save()
    print(txt[:300].replace("\n", " "), "...\n", flush=True)
    return txt

CHAIR = "qwen3.6:35b-mlx"
SEAT = "llama3.1:8b"
guard = ("You are a member of a research council. Be precise, evidence-oriented, "
         "and flag uncertainty. No disallowed content is requested; this is defensive "
         "security research about cryptographic key governance in the AI era.")

brief = run("chair_brief", CHAIR, guard + " You are the council chair (PI).",
    f"Frame a deep-analysis research question for a council. Topic: {TOPIC}\n\n"
    "Output: (1) the precise central question, (2) 4-6 sub-questions assigned across "
    "scouts/analysis/challenge/execution seats, (3) quality criteria for evidence, "
    "(4) what a decision-grade conclusion must contain. Concise, structured.")

s1 = run("seat1_signals_scouts", SEAT, guard + " You are seat-1: signals & scouts.",
    f"Council topic: {TOPIC}\n\nChair brief:\n{brief[:2500]}\n\n"
    "As signals scout: enumerate the strongest current signals that AI changes the "
    "cryptographic key landscape — LLM-generated keys/code, ML-assisted cryptanalysis, "
    "side-channel key extraction, keys embedded in prompts/agents/logs, AI-generated "
    "weak randomness, and defensive uses (anomaly detection in key usage). For each: "
    "what happened, evidence strength, and time horizon. Flag hype vs demonstrated results.")

s2 = run("seat2_analysis", SEAT, guard + " You are seat-2: analysis.",
    f"Council topic: {TOPIC}\n\nChair brief:\n{brief[:1500]}\n\nSeat-1 (signals):\n{s1[:3000]}\n\n"
    "As analyst: structure the impact across the key lifecycle — generation (RNG), "
    "storage/secrets management, distribution/agreement, use (signing/encryption by "
    "agents), rotation, revocation/destruction, and quantum transition. For each phase: "
    "how AI is entering, concrete risks, and mitigations that already exist. Be specific "
    "about mechanisms (entropy sources, HSM/TPM sealing, threshold signatures, PQC KEMs).")

s3 = run("seat3_debate_challenge", SEAT, guard + " You are seat-3: debate & challenge (red team).",
    f"Council topic: {TOPIC}\n\nSeat-1:\n{s1[:2500]}\n\nSeat-2:\n{s2[:2500]}\n\n"
    "As challenger: attack the council's emerging assumptions. Where is the evidence thin, "
    "replayed, or vendor-hyped? Steelman the position that 'AI changes little for keys' "
    "(keys are math; AI doesn't break AES). Identify consensus/collusion risks in this "
    "council itself, and failure modes of AI-assisted key handling (poisoned entropy, "
    "model memorization of secrets, over-trusted agent signers). End with the 3 hardest "
    "open questions.")

s4 = run("seat4_decision_execution", SEAT, guard + " You are seat-4: decision & execution.",
    f"Council topic: {TOPIC}\n\nSeat-2 (analysis):\n{s2[:2500]}\n\nSeat-3 (challenge):\n{s3[:2500]}\n\n"
    "As decision/execution seat: give prioritized, actionable recommendations for a "
    "local-first, privacy-sensitive engineering org adopting AI agents (assume TPM/HSM "
    "available, loopback-only control plane). Cover: key generation standards, prohibiting "
    "LLM-generated key material, secret handling around agents, attestation, crypto-agility "
    "and PQC migration sequencing, monitoring. Order by risk reduction per effort.")

synth = run("chair_synthesis", CHAIR, guard + " You are the council chair (PI) synthesizing.",
    f"Topic: {TOPIC}\n\n--- CHAIR BRIEF ---\n{brief[:2000]}\n\n--- SEAT-1 SIGNALS ---\n{s1[:3500]}\n\n"
    f"--- SEAT-2 ANALYSIS ---\n{s2[:3500]}\n\n--- SEAT-3 CHALLENGE ---\n{s3[:3500]}\n\n"
    f"--- SEAT-4 DECISION ---\n{s4[:3500]}\n\n"
    "Write the council's final deep-analysis synthesis: executive answer in one paragraph, "
    "the mechanism-by-mechanism findings, consensus points, unresolved dissent/open questions, "
    "and a prioritized action list. Distinguish demonstrated capability from speculation. "
    "Markdown-friendly headings.")

print("DONE", list(results.keys()))
