use bsl_ir::*;
use bsl_semantics::{bind_module, ContextRegistry};
use bsl_syntax::{parse_module, SourceId, SourceText, UnaryOp};

fn lower(src: &str) -> LowerResult {
    let text = SourceText::new(SourceId(0), "def.os", src);
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let bound = bind_module(&parsed.module, &ContextRegistry::new());
    assert!(bound.diagnostics.is_empty(), "{:?}", bound.diagnostics);
    let result = lower_module(&bound.module, "def");
    assert_eq!(
        result.module.validate(),
        Ok(()),
        "{:?}",
        result.module.validate()
    );
    result
}

#[test]
fn literal_defaults_get_appended_thunk_functions_and_ids() {
    let result = lower(
        "Процедура П(А = 1, Б = \"x\", В = Неопределено, Г = -5, Д = Истина)\n\
         КонецПроцедуры",
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let method = result
        .module
        .functions
        .iter()
        .find(|f| f.name == "П")
        .unwrap();
    assert_eq!(method.id, 1);
    assert_eq!(method.params.len(), 5);
    let thunk_ids: Vec<_> = method
        .params
        .iter()
        .map(|p| p.default_thunk.expect("default thunk"))
        .collect();
    assert_eq!(thunk_ids, vec![2, 3, 4, 5, 6]);
    let names: Vec<_> = thunk_ids
        .iter()
        .map(|id| result.module.functions[*id as usize].name.as_str())
        .collect();
    assert_eq!(
        names,
        vec![
            "$default_П_А",
            "$default_П_Б",
            "$default_П_В",
            "$default_П_Г",
            "$default_П_Д"
        ]
    );
    for id in &thunk_ids {
        let thunk = &result.module.functions[*id as usize];
        assert_eq!(thunk.id, *id);
        assert!(thunk.params.is_empty());
        assert_eq!(thunk.blocks.len(), 1);
        assert!(matches!(
            thunk.blocks[0].terminator,
            AirTerminator::Return { value: Some(_) }
        ));
        assert!(thunk.blocks[0]
            .ops
            .iter()
            .any(|o| matches!(o.instr, AirInstr::Const { .. })));
    }
    let negative = &result.module.functions[thunk_ids[3] as usize];
    assert!(negative.blocks[0].ops.iter().any(|o| matches!(
        o.instr,
        AirInstr::Unary {
            op: UnaryOp::Minus,
            ..
        }
    )));
}

#[test]
fn param_without_default_has_no_thunk_and_non_literal_default_is_diagnosed() {
    let result = lower(
        "Процедура П(А, Б = Ф())\n\
         КонецПроцедуры\n\
         Функция Ф()\n\
             Возврат 1;\n\
         КонецФункции",
    );
    let method = result
        .module
        .functions
        .iter()
        .find(|f| f.name == "П")
        .unwrap();
    assert_eq!(method.params[0].optional, false);
    assert_eq!(method.params[0].default_thunk, None);
    assert_eq!(method.params[1].optional, true);
    let thunk_id = method.params[1]
        .default_thunk
        .expect("thunk exists even for diagnosed default");
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.code == "air.non_literal_default"),
        "{:?}",
        result.diagnostics
    );
    let thunk = &result.module.functions[thunk_id as usize];
    assert!(thunk.blocks[0].ops.iter().any(|o| matches!(
        o.instr,
        AirInstr::Const {
            value: AirConst::Undefined,
            ..
        }
    )));
    assert_eq!(result.module.validate(), Ok(()));
}
