"""Assemble the local architectural audit and validate source-link bounds."""

from pathlib import Path
import json
import re

BASE = Path(__file__).resolve().parent
ROOT = BASE.parent.parent
SOURCES = [
    "01-msr-cpuid.md", "02-emulation-rip.md", "03-nested-svm.md",
    "04-state-context.md", "05-memory-npt.md", "06-interrupts-apic.md",
    "07-devices-identity.md", "08-platform-firmware.md",
]
PATTERN = re.compile(r"^#{2,3} ((?:MSR|EM|NS|CTX|MEM|APIC|DEV|PLAT)-(?:\d+|C\d+))\s+[—–-]\s+(.+)$", re.M)
BANDS = ["Critical", "High", "Medium", "Low", "Investigation", "Unclassified"]
STATUS = {
    "MEM-08": "Latent API defect; no current production caller found",
    "MEM-09": "Latent API defect; no current production caller found",
    "MEM-10": "Restricted API defect; no complete current guest detector established",
    "MEM-C1": "Candidate; native architectural boundary oracle required",
    "CTX-09": "Inherited-state validation gap; no guest reproduction",
    "PLAT-06": "Platform lifecycle coverage gap; no demonstrated guest detector",
    "PLAT-07": "Outer-VM fixture artifact; not a bare-metal Pulzar defect",
}
OVERRIDES = {
    "CTX-01": ["High", "Trivial; CPL3", "Confirmed public ABI"],
    "CTX-02": ["High", "Trivial; CPL3, destructive outcome", "Confirmed"],
    "CTX-03": ["High", "Simple CPL0, supported PMU", "Confirmed missing mediation; hardware-dependent"],
    "CTX-04": ["High", "CPL0, branch-recording hardware", "Confirmed missing separation; observed addresses untested"],
    "CTX-05": ["High", "CPL0, IBS hardware, sampling fixture", "Confirmed missing separation; observed addresses untested"],
    "CTX-06": ["Medium", "CPL0, second CPU + startup trampoline", "Confirmed"],
    "CTX-07": ["Medium", "CPL0, second CPU + startup trampoline", "Confirmed source/spec mismatch; guest test outstanding"],
    "CTX-08": ["Medium", "Controlled firmware, supported SPEC_CTRL", "Confirmed initial-state gap"],
    "CTX-09": ["Medium", "CET-enabled firmware", "Validation gap"],
    "PLAT-01": ["Medium", "Guest UEFI before EBS", "Confirmed trust gap"],
    "PLAT-02": ["Medium", "Guest UEFI; retain a copy", "Confirmed exposure; cleanup failure conditional"],
    "PLAT-03": ["Low", "Firmware/kernel memory-map baseline", "Fingerprint, not unique proof"],
    "PLAT-04": ["Low", "ESP/firmware access or trusted baseline", "Boot artifacts; measurements platform-dependent"],
    "PLAT-05": ["Low", "UART access / initial display", "Configuration-dependent fingerprint"],
    "PLAT-06": ["Medium", "Power/SMM hardware fixture", "Coverage gap, not a demonstrated failure"],
    "PLAT-07": ["Low", "Ordinary guest in QEMU fixture", "Outer VM, not a bare-metal Pulzar defect"],
}
# Strongest directly actionable items precede conditional findings in each band.
FRONT = ["CTX-02", "CTX-01", "NS-01", "EM-01", "EM-03", "NS-02", "NS-03", "NS-05", "MSR-03", "MSR-05"]


def clean_cell(value):
    return value.strip().replace("**", "").replace("`", "")


def source_links(body):
    def convert(match):
        label = match.group(1)
        relative = match.group(2)
        line = match.group(3)
        return f"[{label}]({ROOT.as_posix()}/{relative}:{line})"
    return re.sub(r"`((crates/[^`\s:]+):(\d+)(?:[-–]\d+)?)`", convert, body)


def read_source(name):
    text = (BASE / name).read_text(encoding="utf-8-sig")
    rows = {}
    columns = []
    for line in text.splitlines():
        if not line.startswith("|"):
            continue
        cells = [clean_cell(cell) for cell in line.strip().strip("|").split("|")]
        if cells and cells[0].lower() == "id":
            columns = [cell.lower() for cell in cells]
        elif cells and re.fullmatch(r"(?:MSR|EM|NS|MEM|APIC|DEV)-(?:\d+|C\d+)", cells[0]):
            rows[cells[0]] = dict(zip(columns, cells))
    headings = list(re.finditer(r"^(#{2,6}) .+$", text, re.M))
    records = []
    extras = []
    for index, heading in enumerate(headings):
        depth = len(heading.group(1))
        end = next((other.start() for other in headings[index + 1:] if len(other.group(1)) <= depth), len(text))
        section = text[heading.start():end].strip()
        found = PATTERN.match(section)
        if found:
            ident, title = found.groups()
            body = section.split("\n", 1)[1].strip()
            if ident.startswith("MSR-C"):
                # Retained with their complete original investigation section below.
                continue
            if ident in OVERRIDES:
                severity, ease, confidence = OVERRIDES[ident]
            else:
                row = rows.get(ident, {})
                severity = row.get("severity", row.get("priority", "Unclassified"))
                ease = next((value for key, value in row.items() if any(word in key for word in ["ease", "effort", "detection", "precondition"])), "See evidence")
                confidence = row.get("confidence", "See evidence")
            band = next((value for value in BANDS if value.lower() in severity.lower()), "Unclassified")
            records.append(dict(id=ident, title=title, severity=severity, band=band,
                                ease=ease, confidence=confidence, status=STATUS.get(ident, "See explicit conditions and evidence"), source=name, body=source_links(body)))
        elif depth == 2 and any(word in heading.group(0).lower() for word in ["candidate", "investigation", "unresolved", "already", "correct", "sound", "experiment", "coverage", "validation-harness", "limits", "boundaries", "verification", "not established", "not confirmed", "rejected", "rechecked", "references", "implementation order", "uncertainties", "checked behavior"]):
            extras.append(section)
    return records, extras


def main():
    findings = []
    extras = []
    missing = []
    for name in SOURCES:
        if not (BASE / name).exists():
            missing.append(name)
            continue
        records, appendix = read_source(name)
        findings.extend(records)
        extras.extend((name, part) for part in appendix)
    findings.sort(key=lambda item: (
        BANDS.index(item["band"]),
        FRONT.index(item["id"]) if item["id"] in FRONT else len(FRONT),
        item["id"],
    ))
    (BASE / "findings.json").write_text(json.dumps(findings, indent=2, ensure_ascii=False), encoding="utf-8")
    intro = (BASE / "report-introduction.md").read_text(encoding="utf-8")
    document = [intro.rstrip(), "", "## Priority index", "",
                "Severity ranks repair urgency and architectural impact. Detection effort and confidence remain separate. A high-severity conditional risk is not a confirmed universal detector. Overlapping mechanisms are cross-referenced in the detailed entries; identifiers count audit entries, not independent exploits.", "",
                "| ID | Severity | Finding | Detection effort / prerequisites | Confidence |",
                "|---|---|---|---|---|"]
    for item in findings:
        title = item["title"].replace("|", "\\|")
        confidence = item["confidence"].replace("|", "\\|")
        document.append(f'| [{item["id"]}](#{item["id"].lower()}) | {item["severity"]} | {title} | {item["ease"]} | {confidence} |')
    for band in BANDS:
        entries = [item for item in findings if item["band"] == band]
        if not entries:
            continue
        document.extend(["", f"## {band} priority findings", ""])
        for item in entries:
            body = re.sub(r"^(#{2,5}) ", r"#\1 ", item["body"], flags=re.M)
            document.extend([f'<a id="{item["id"].lower()}"></a>', "",
                             f'### {item["id"]} — {item["title"]}', "",
                             f'**Priority: {item["severity"]}. Access/effort: {item["ease"]}. Confidence: {item["confidence"]}.**', "",
                             *([f'**Status: {item["status"]}.**', ""] if item["id"] in STATUS else []), body, ""])
    document.extend(["## Open verification targets, sound paths, and supporting evidence", "",
                     "The following domain notes retain uncertainties and counterexamples. They are part of the audit, but are not additional confirmed defects. Confirm the candidate's architectural premise and actual exit path before implementing a change.", ""])
    for name, part in extras:
        part = re.sub(r"^(#{2,5}) ", r"#\1 ", source_links(part), flags=re.M)
        document.extend([f'*Domain source: [{name}]({BASE.as_posix()}/{name}).*', "", part, ""])
    document.extend(["## Audit files and validation", ""])
    document.append((BASE / "validation.md").read_text(encoding="utf-8").strip())
    document.append("")
    result = "\n".join(document)
    (BASE / "REPORT.md").write_text(result, encoding="utf-8")
    issues = []
    for relative, line in re.findall(r"pulzar-hypervisor/(crates/[^):\s]+):(\d+)\)", result):
        path = ROOT / relative
        if not path.exists():
            issues.append(f"Missing source: {relative}")
        elif int(line) > len(path.read_text(encoding="utf-8-sig").splitlines()):
            issues.append(f"Out-of-bounds line: {relative}:{line}")
    identifiers = [item["id"] for item in findings]
    expected = sum(sum(not ident.startswith("MSR-C") for ident, _ in PATTERN.findall((BASE / name).read_text(encoding="utf-8-sig"))) for name in SOURCES if (BASE / name).exists())
    status = {"entries": len(findings), "expected_entries": expected, "duplicate_ids": sorted({ident for ident in identifiers if identifiers.count(ident) > 1}), "bands": {b: sum(i["band"] == b for i in findings) for b in BANDS}, "missing_reports": missing, "source_link_errors": sorted(set(issues))}
    (BASE / "assembly-validation.json").write_text(json.dumps(status, indent=2), encoding="utf-8")
    print(json.dumps(status, indent=2))


if __name__ == "__main__":
    main()
