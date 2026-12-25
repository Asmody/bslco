use bsl_ir::*;
use bsl_semantics::{bind_module, ContextRegistry};
use bsl_syntax::{parse_module, SourceId, SourceText};

fn render_module(module: &AirModule) -> String {
    let mut out = String::new();
    out.push_str(&format!("module {}\n", module.name));
    for (index, g) in module.globals.iter().enumerate() {
        out.push_str(&format!(
            "global #{} {} export={}\n",
            index, g.name, g.export
        ));
    }
    for f in &module.functions {
        let params: Vec<_> = f.params.iter().map(|p| p.name.clone()).collect();
        out.push_str(&format!("func #{} {} params={:?}\n", f.id, f.name, params));
        for b in &f.blocks {
            out.push_str(&format!("  block {}\n", b.id));
            for op in &b.ops {
                out.push_str(&format!("    {:?} unwind={:?}\n", op.instr, op.unwind));
            }
            out.push_str(&format!("    -> {:?}\n", b.terminator));
        }
    }
    out
}

#[test]
fn snapshot_lowered_module_structure() {
    let text = SourceText::new(
        SourceId(0),
        "snap.os",
        "Перем Счетчик Экспорт;\nФункция Удвоить(Знач Х)\nВозврат Х * 2;\nКонецФункции\nПроцедура П()\nСчетчик = 1;\nКонецПроцедуры",
    );
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let bound = bind_module(&parsed.module, &ContextRegistry::new());
    assert!(bound.diagnostics.is_empty(), "{:?}", bound.diagnostics);
    let lowered = lower_module(&bound.module, "snap");
    assert_eq!(
        lowered.module.validate(),
        Ok(()),
        "{:?}",
        lowered.module.validate()
    );
    let rendered = render_module(&lowered.module);
    assert!(
        rendered.contains("global #0 Счетчик export=true"),
        "{rendered}"
    );
    assert!(rendered.contains("func #0 $entry"), "{rendered}");
    assert!(rendered.contains("func #1 Удвоить"), "{rendered}");
    assert!(rendered.contains("func #2 П"), "{rendered}");
    assert!(rendered.contains("SlotSet { slot: Global(0)"), "{rendered}");
    assert!(rendered.contains("Binary { dest:"), "{rendered}");
    assert!(rendered.contains("-> Return"), "{rendered}");
}
