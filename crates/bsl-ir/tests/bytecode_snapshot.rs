use bsl_ir::*;
use bsl_semantics::{bind_module, ContextRegistry};
use bsl_syntax::{parse_module, SourceId, SourceText};

#[test]
fn disassembly_golden_snapshot() {
    let src = "Перем Счетчик Экспорт;\n\
               Функция Удвоить(Знач Х)\n\
               Возврат Х * 2;\n\
               КонецФункции\n\
               Процедура П()\n\
               Счетчик = 1;\n\
               КонецПроцедуры";
    let text = SourceText::new(SourceId(0), "snap.os", src);
    let parsed = parse_module(&text);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let bound = bind_module(&parsed.module, &ContextRegistry::new());
    assert!(bound.diagnostics.is_empty(), "{:?}", bound.diagnostics);
    let lowered = lower_module(&bound.module, "snap");
    assert!(lowered.diagnostics.is_empty(), "{:?}", lowered.diagnostics);
    let optimized = optimize_module(&lowered.module);
    let bytecode = encode_module(&optimized).expect("encode");
    assert_eq!(bytecode.validate(), Ok(()));
    let disasm = disassemble_module(&bytecode);
    assert_eq!(
        disasm,
        disassemble_module(&bytecode),
        "disassembly must be deterministic"
    );
    let expected = "\
module snap
global #0 Счетчик export=true
func #0 $entry registers=0 params=[]
  pc 0: Return { value: None }
func #1 Удвоить registers=3 params=[Х:val]
  consts: [Number(\"2\")]
  pc 0: LoadSlot { dest: 0, slot: Local(0) }
  pc 1: LoadConst { dest: 1, const_index: 0 }
  pc 2: Binary { dest: 2, op: Mul, left: 0, right: 1 }
  pc 3: Return { value: Some(2) }
func #2 П registers=1 params=[]
  consts: [Number(\"1\")]
  pc 0: LoadConst { dest: 0, const_index: 0 }
  pc 1: StoreSlot { slot: Global(0), src: 0 }
  pc 2: Return { value: None }
";
    assert_eq!(disasm, expected);
}
