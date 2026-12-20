#!/usr/bin/env python3
"""IFC usability gate for CADaddy exports (coordinator 12-19, owner: "a more usable BIM model").

    python3 ifcgate.py model.ifc [--json out.json] [--strict]

Reads an IFC (STEP) file line by line, no libraries, and grades how usable it is in other BIM
tools: real classes instead of proxies, standard property sets, types with shared geometry,
colours, solid shapes, connections, classification, georeferencing, size. Each rule prints
PASS / FAIL with the measured value and the target. --strict exits 1 on any FAIL.

The rules are general (any building, any job); nothing here names a project.
"""
import collections, json, re, sys

if len(sys.argv) < 2:
    sys.exit(__doc__)
path = sys.argv[1]
jpath = sys.argv[sys.argv.index("--json") + 1] if "--json" in sys.argv else None
strict = "--strict" in sys.argv

LINE = re.compile(rb"^#\d+\s*=\s*([A-Z0-9_]+)\(")
STR1 = re.compile(rb"\(\s*'[^']*'\s*,\s*[^,]*,\s*'((?:[^']|'')*)'")  # GlobalId, OwnerHistory, Name
PSET_NAME = STR1
PROP_NAME = re.compile(rb"\(\s*'((?:[^']|'')*)'")

# Physical element classes (IfcElement subtypes that carry geometry in a CADaddy export).
DEVICE_CLASSES = {"IFCLIGHTFIXTURE", "IFCOUTLET", "IFCSWITCHINGDEVICE", "IFCJUNCTIONBOX", "IFCALARM",
                  "IFCSENSOR", "IFCCOMMUNICATIONSAPPLIANCE", "IFCAUDIOVISUALAPPLIANCE", "IFCELECTRICAPPLIANCE",
                  "IFCPROTECTIVEDEVICE", "IFCSANITARYTERMINAL", "IFCFIRESUPPRESSIONTERMINAL", "IFCAIRTERMINAL",
                  "IFCUNITARYCONTROLELEMENT", "IFCCONTROLLER", "IFCFLOWTERMINAL", "IFCLAMP"}
SPATIAL = {"IFCPROJECT", "IFCSITE", "IFCBUILDING", "IFCBUILDINGSTOREY", "IFCSPACE", "IFCGRID", "IFCANNOTATION"}
WIRING_DEVICES = {"IFCLIGHTFIXTURE", "IFCOUTLET", "IFCSWITCHINGDEVICE"}
ELEMENT_HINT = re.compile(r"^IFC(?!REL|PROPERTY|QUANTITY|CARTESIAN|DIRECTION|AXIS|LOCALPLACEMENT|SHAPE|PRODUCTDEFINITION|"
                          r"POLYGONAL|INDEXED|TRIANGULATED|GEOMETRIC|SIUNIT|UNIT|CONVERSION|DIMENSIONAL|MEASURE|MATERIAL|"
                          r"OWNERHISTORY|PERSON|ORGANIZATION|APPLICATION|ELEMENTQUANTITY|LABEL|TEXT|IDENTIFIER|REAL|INTEGER|"
                          r"BOOLEAN|LOGICAL|LENGTH|AREA|VOLUME|POSITIVE|PLANE|COUNT|STYLED|SURFACE|COLOUR|PRESENTATION|"
                          r"CLASSIFICATION|MAPCONVERSION|PROJECTEDCRS|REPRESENTATION|MAPPEDITEM|EXTRUDED|SWEPT|ARBITRARY|"
                          r"RECTANGLE|CIRCLE|POLYLINE|POLYLOOP|FACE|CLOSEDSHELL|OPENSHELL|CONNECTEDFACESET|SHELLBASED|"
                          r"BOOLEANRESULT|BOOLEANCLIPPING|HALFSPACE|COMPOSITECURVE|TRIMMEDCURVE|GRIDAXIS|VIRTUALGRIDINTERSECTION|"
                          r"DISTRIBUTIONSYSTEM|DISTRIBUTIONCIRCUIT|SYSTEM|GROUP|ZONE|DISTRIBUTIONPORT|PORT|TYPE|"
                          r"GRID|ANNOTATION|OPENINGELEMENT|CURVESTYLE|FILLAREA|TEXTSTYLE|"
                          r"BLOBTEXTURE|IMAGETEXTURE|TEXTURE|INDEXEDCOLOURMAP|COLOURRGBLIST|PIXELTEXTURE)[A-Z]+$")

cnt = collections.Counter()
nbytes = 0
pset_names = collections.Counter()
prop_names = collections.Counter()
names_by_class = collections.defaultdict(collections.Counter)
ve_named = 0
with open(path, "rb") as f:
    for line in f:
        nbytes += len(line)
        m = LINE.match(line)
        if not m:
            continue
        t = m.group(1).decode()
        cnt[t] += 1
        if t == "IFCPROPERTYSET":
            n = PSET_NAME.search(line)
            pset_names[n.group(1).decode(errors="replace") if n else "?"] += 1
        elif t == "IFCPROPERTYSINGLEVALUE":
            n = PROP_NAME.search(line)
            prop_names[n.group(1).decode(errors="replace") if n else "?"] += 1
        elif ELEMENT_HINT.match(t) and t not in SPATIAL and t != "IFCOPENINGELEMENT":
            n = STR1.search(line)
            name = n.group(1).decode(errors="replace") if n else ""
            if name.upper().startswith("VE-"):
                ve_named += 1
            if t == "IFCBUILDINGELEMENTPROXY":
                names_by_class[t][re.sub(r"[\d.]+", "#", name)[:40]] += 1

elements = {t: c for t, c in cnt.items() if ELEMENT_HINT.match(t) and t not in SPATIAL and not t.endswith("TYPE") and t != "IFCOPENINGELEMENT"}
n_el = sum(elements.values()) or 1
proxies = cnt["IFCBUILDINGELEMENTPROXY"]
devices = sum(cnt[t] for t in WIRING_DEVICES)
proxy_devices = sum(v for k, v in names_by_class["IFCBUILDINGELEMENTPROXY"].items() if k.lower() in ("device", "devices", "luminaire", "receptacle", "switch", "fixture"))
psets_total = sum(pset_names.values()) or 1
std_psets = sum(v for k, v in pset_names.items() if k.startswith("Pset_") and k != "Pset_CADaddy")
custom_psets = psets_total - std_psets
props_total = sum(prop_names.values())
types = sum(c for t, c in cnt.items() if t.endswith("TYPE") and t.startswith("IFC") and t not in ("IFCPROPERTYENUMERATEDVALUE",))
rel_type = cnt["IFCRELDEFINESBYTYPE"]
mapped = cnt["IFCMAPPEDITEM"]
reps = cnt["IFCSHAPEREPRESENTATION"] or 1
styled = cnt["IFCSTYLEDITEM"]
solids = cnt["IFCEXTRUDEDAREASOLID"] + cnt["IFCSWEPTDISKSOLID"] + cnt["IFCSWEPTDISKSOLIDPOLYGONAL"] + cnt["IFCFIXEDREFERENCESWEPTAREASOLID"]
meshes = cnt["IFCPOLYGONALFACESET"] + cnt["IFCTRIANGULATEDFACESET"] + cnt["IFCFACETEDBREP"]
linear = sum(cnt[t] for t in ("IFCWALL", "IFCWALLSTANDARDCASE", "IFCSLAB", "IFCPIPESEGMENT", "IFCDUCTSEGMENT", "IFCCABLECARRIERSEGMENT", "IFCBEAM", "IFCMEMBER", "IFCCOLUMN"))
ports = cnt["IFCDISTRIBUTIONPORT"]
conn = cnt["IFCRELCONNECTSPORTS"]
mep_runs = sum(cnt[t] for t in ("IFCPIPESEGMENT", "IFCPIPEFITTING", "IFCDUCTSEGMENT", "IFCDUCTFITTING", "IFCCABLECARRIERSEGMENT", "IFCCABLECARRIERFITTING", "IFCCABLESEGMENT"))
circuits = cnt["IFCDISTRIBUTIONCIRCUIT"]
classif = cnt["IFCCLASSIFICATIONREFERENCE"]
georef = cnt["IFCMAPCONVERSION"]
kb_per = nbytes / 1024 / n_el

R = []
def rule(rid, what, value, target, ok):
    R.append({"id": rid, "rule": what, "value": value, "target": target, "pass": bool(ok)})

rule("G1", "VE / design-option elements left out by default (names starting VE-)", ve_named, "0", ve_named == 0)
rule("G2", "untyped proxies (IfcBuildingElementProxy) share of elements", f"{proxies/n_el*100:.1f}% ({proxies:,})", "< 2%", proxies / n_el < 0.02)
rule("G3", "wiring devices carry their class (light fixtures, outlets, switches), none left as proxies named device", f"{devices:,} classed, {proxy_devices:,} proxies named device", "> 0 classed, 0 proxies", devices > 0 and proxy_devices == 0)
rule("G4", "standard Pset_* sets share of property sets", f"{std_psets/psets_total*100:.1f}%", ">= 50%", std_psets / psets_total >= 0.5)
rule("G5", "properties per element (CADaddy bookkeeping off by default)", f"{props_total/n_el:.1f}", "<= 8", props_total / n_el <= 8)
rule("G6", "elements typed (IfcRelDefinesByType present)", f"{rel_type:,} rels, {types:,} type objects", "> 0", rel_type > 0)
rule("G7", "shared geometry (IfcMappedItem share of shape representations)", f"{mapped/reps*100:.1f}%", ">= 30%", mapped / reps >= 0.30)
rule("G8", "colours (IfcStyledItem present)", f"{styled:,}", "> 0", styled > 0)
rule("G9", "solid shapes (extrusions / swept solids) vs linear elements", f"{solids:,} solids for {linear:,} linear elements; {meshes:,} meshes", ">= 50% of linear", linear == 0 or solids / linear >= 0.5)
rule("G10", "MEP connectivity (IfcRelConnectsPorts per run piece)", f"{conn:,} connections, {ports:,} ports for {mep_runs:,} run pieces", ">= 0.5 per piece", mep_runs == 0 or conn / mep_runs >= 0.5)
rule("G11", "electrical circuits as objects (IfcDistributionCircuit)", f"{circuits:,}", "> 0 when circuits exist", circuits > 0)
rule("G12", "classification references (Uniformat / MasterFormat / OmniClass)", f"{classif:,}", "> 0", classif > 0)
rule("G13", "georeferenced (IfcMapConversion)", f"{georef}", ">= 1 when the site is located", georef >= 1)
rule("G14", "file size per element", f"{kb_per:.2f} KB", "<= 1.5 KB", kb_per <= 1.5)

print(f"{path}: {nbytes/1e9:.2f} GB, {sum(cnt.values()):,} entities, {n_el:,} elements")
for r in R:
    print(f"  {'PASS' if r['pass'] else 'FAIL'}  {r['id']:4s} {r['rule']}: {r['value']}  (target {r['target']})")
print(f"  {sum(r['pass'] for r in R)}/{len(R)} pass")
print("  elements by class:", ", ".join(f"{t[3:]} {c:,}" for t, c in sorted(elements.items(), key=lambda x: -x[1])[:25]))
print("  proxies by name:", ", ".join(f"{k} {v:,}" for k, v in names_by_class["IFCBUILDINGELEMENTPROXY"].most_common(12)))
print("  property sets:", ", ".join(f"{k} {v:,}" for k, v in pset_names.most_common(8)))
if jpath:
    json.dump({"file": path, "bytes": nbytes, "elements": n_el, "rules": R, "classes": elements,
               "psets": dict(pset_names.most_common(40)), "proxy_names": dict(names_by_class["IFCBUILDINGELEMENTPROXY"].most_common(40))},
              open(jpath, "w"), indent=1)
sys.exit(1 if strict and not all(r["pass"] for r in R) else 0)
