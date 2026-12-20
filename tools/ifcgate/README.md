# IFC usability gate

`ifcgate.py` grades how usable a CADaddy IFC export is in other BIM tools (Revit, Navisworks,
Solibri, BIMcollab, Bonsai, phone viewers). It reads the STEP file line by line with plain Python 3
(no libraries), so it runs anywhere, on files of any size (a 2 GB export takes about 40 s).

```sh
cadaddy-cli convert model.cdy model.ifc
python3 tools/ifcgate/ifcgate.py model.ifc            # table of rules, PASS / FAIL
python3 tools/ifcgate/ifcgate.py model.ifc --json g.json --strict   # exit 1 on any FAIL
```

| Rule | What it checks | Target |
|---|---|---|
| G1 | design options (value-engineering alternates, names starting `VE-`) left out by default | 0 |
| G2 | untyped `IfcBuildingElementProxy` share of elements | < 2% |
| G3 | wiring devices classed as `IfcLightFixture` / `IfcOutlet` / `IfcSwitchingDevice`, none left as proxies named `device` | > 0 classed, 0 proxies |
| G4 | standard `Pset_*` share of property sets | >= 50% |
| G5 | properties per element (CADaddy's own bookkeeping off by default) | <= 8 |
| G6 | element types (`IfcRelDefinesByType`) | > 0 |
| G7 | shared geometry (`IfcMappedItem` share of shape representations) | >= 30% |
| G8 | colours (`IfcStyledItem`) | > 0 |
| G9 | solid shapes (extrusions, swept solids) for walls, slabs, framing, pipe, duct, raceway | >= 50% |
| G10 | MEP connectivity (`IfcRelConnectsPorts` per run piece) | >= 0.5 |
| G11 | electrical circuits as objects (`IfcDistributionCircuit`) | > 0 |
| G12 | classification references (Uniformat / MasterFormat / OmniClass) | > 0 |
| G13 | georeferencing (`IfcMapConversion`) | >= 1 when the site is located |
| G14 | file size per element | <= 1.5 KB |

The thresholds are first targets, not the standard; tighten them as the export improves. The
rules are general: nothing here names a project or a job.
