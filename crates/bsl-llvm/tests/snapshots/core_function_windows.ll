define dso_local i32 @bsl_fn_m0_f1(ptr %rt, ptr %args, i32 %argc, ptr %out) {
entry:
  %slots = alloca [6 x %bsl.Value], align 8
  %bsl.retval = alloca %bsl.Value, align 8
  %slotp.0 = getelementptr inbounds %bsl.Value, ptr %slots, i64 0
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.0, align 8
  %slotp.1 = getelementptr inbounds %bsl.Value, ptr %slots, i64 1
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.1, align 8
  %slotp.2 = getelementptr inbounds %bsl.Value, ptr %slots, i64 2
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.2, align 8
  %slotp.3 = getelementptr inbounds %bsl.Value, ptr %slots, i64 3
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.3, align 8
  %slotp.4 = getelementptr inbounds %bsl.Value, ptr %slots, i64 4
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.4, align 8
  %slotp.5 = getelementptr inbounds %bsl.Value, ptr %slots, i64 5
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.5, align 8
  call void @bsl_frame_push(ptr %rt, ptr %slots, ptr @bsl.frame.m0.f1)
  %argc.too_many = icmp ugt i32 %argc, 2
  br i1 %argc.too_many, label %bsl.bind.too_many, label %bsl.bind.0
bsl.bind.too_many:
  %st.6 = call i32 @bsl_raise_message(ptr %rt, ptr @bsl.str.m0.0, i32 69)
  switch i32 %st.6, label %bsl.exit.internal [ i32 1, label %bsl.exit.bsl ]
bsl.bind.0:
  %has.7 = icmp ugt i32 %argc, 0
  br i1 %has.7, label %bsl.bind.0.present, label %bsl.bind.0.missing
bsl.bind.0.present:
  %argp.8 = getelementptr inbounds %bsl.Value, ptr %args, i64 0
  %argv.9 = load %bsl.Value, ptr %argp.8, align 8
  %tag.10 = extractvalue %bsl.Value %argv.9, 0
  %omitted.11 = icmp eq i8 %tag.10, 10
  br i1 %omitted.11, label %bsl.bind.0.omitted, label %bsl.bind.0.value
bsl.bind.0.omitted:
  %slotp.12 = getelementptr inbounds %bsl.Value, ptr %slots, i64 0
  store %bsl.Value { i8 0, [7 x i8] zeroinitializer, i64 0 }, ptr %slotp.12, align 8
  br label %bsl.bind.1
bsl.bind.0.missing:
  %st.13 = call i32 @bsl_raise_message(ptr %rt, ptr @bsl.str.m0.1, i32 68)
  switch i32 %st.13, label %bsl.exit.internal [ i32 1, label %bsl.exit.bsl ]
bsl.bind.0.value:
  %slotp.14 = getelementptr inbounds %bsl.Value, ptr %slots, i64 0
  store %bsl.Value %argv.9, ptr %slotp.14, align 8
  br label %bsl.bind.1
bsl.bind.1:
  %has.15 = icmp ugt i32 %argc, 1
  br i1 %has.15, label %bsl.bind.1.present, label %bsl.bind.1.missing
bsl.bind.1.present:
  %argp.16 = getelementptr inbounds %bsl.Value, ptr %args, i64 1
  %argv.17 = load %bsl.Value, ptr %argp.16, align 8
  %tag.18 = extractvalue %bsl.Value %argv.17, 0
  %omitted.19 = icmp eq i8 %tag.18, 10
  br i1 %omitted.19, label %bsl.bind.1.omitted, label %bsl.bind.1.value
bsl.bind.1.omitted:
  br label %bsl.bind.1.default
bsl.bind.1.missing:
  br label %bsl.bind.1.default
bsl.bind.1.value:
  %slotp.20 = getelementptr inbounds %bsl.Value, ptr %slots, i64 1
  store %bsl.Value %argv.17, ptr %slotp.20, align 8
  br label %air.b0
bsl.bind.1.default:
  %slotp.21 = getelementptr inbounds %bsl.Value, ptr %slots, i64 1
  %st.22 = call i32 @bsl_fn_m0_f2(ptr %rt, ptr null, i32 0, ptr %slotp.21)
  switch i32 %st.22, label %bsl.exit.internal [ i32 0, label %air.cont.0 i32 1, label %bsl.exit.bsl ]
air.cont.0:
  br label %air.b0
air.b0:
  %slotp.23 = getelementptr inbounds %bsl.Value, ptr %slots, i64 2
  %slotp.24 = getelementptr inbounds %bsl.Value, ptr %slots, i64 0
  %slotv.25 = load %bsl.Value, ptr %slotp.24, align 8
  %tag.26 = extractvalue %bsl.Value %slotv.25, 0
  %isref.27 = icmp eq i8 %tag.26, 9
  br i1 %isref.27, label %bsl.loc.get.slow.2, label %bsl.loc.get.fast.1
bsl.loc.get.fast.1:
  store %bsl.Value %slotv.25, ptr %slotp.23, align 8
  br label %bsl.loc.get.join.3
bsl.loc.get.slow.2:
  %st.28 = call i32 @bsl_local_get(ptr %rt, ptr %slots, i32 0, ptr %slotp.23)
  switch i32 %st.28, label %bsl.exit.internal [ i32 0, label %air.cont.4 i32 1, label %bsl.exit.bsl ]
air.cont.4:
  br label %bsl.loc.get.join.3
bsl.loc.get.join.3:
  %slotp.29 = getelementptr inbounds %bsl.Value, ptr %slots, i64 3
  %slotp.30 = getelementptr inbounds %bsl.Value, ptr %slots, i64 1
  %slotv.31 = load %bsl.Value, ptr %slotp.30, align 8
  %tag.32 = extractvalue %bsl.Value %slotv.31, 0
  %isref.33 = icmp eq i8 %tag.32, 9
  br i1 %isref.33, label %bsl.loc.get.slow.6, label %bsl.loc.get.fast.5
bsl.loc.get.fast.5:
  store %bsl.Value %slotv.31, ptr %slotp.29, align 8
  br label %bsl.loc.get.join.7
bsl.loc.get.slow.6:
  %st.34 = call i32 @bsl_local_get(ptr %rt, ptr %slots, i32 1, ptr %slotp.29)
  switch i32 %st.34, label %bsl.exit.internal [ i32 0, label %air.cont.8 i32 1, label %bsl.exit.bsl ]
air.cont.8:
  br label %bsl.loc.get.join.7
bsl.loc.get.join.7:
  %slotp.35 = getelementptr inbounds %bsl.Value, ptr %slots, i64 2
  %slotp.36 = getelementptr inbounds %bsl.Value, ptr %slots, i64 3
  %slotp.37 = getelementptr inbounds %bsl.Value, ptr %slots, i64 4
  %binl.38 = load %bsl.Value, ptr %slotp.35, align 8
  %binr.39 = load %bsl.Value, ptr %slotp.36, align 8
  %ltag.40 = extractvalue %bsl.Value %binl.38, 0
  %rtag.41 = extractvalue %bsl.Value %binr.39, 0
  %lint.42 = icmp eq i8 %ltag.40, 3
  %rint.43 = icmp eq i8 %rtag.41, 3
  %bothint.44 = and i1 %lint.42, %rint.43
  br i1 %bothint.44, label %bsl.bin.fast.9, label %bsl.bin.slow.10
bsl.bin.fast.9:
  %l.45 = extractvalue %bsl.Value %binl.38, 2
  %r.46 = extractvalue %bsl.Value %binr.39, 2
  %ovf.47 = call { i64, i1 } @llvm.sadd.with.overflow.i64(i64 %l.45, i64 %r.46)
  %sum.48 = extractvalue { i64, i1 } %ovf.47, 0
  %ov.49 = extractvalue { i64, i1 } %ovf.47, 1
  br i1 %ov.49, label %bsl.bin.slow.10, label %bsl.bin.ok.12
bsl.bin.ok.12:
  %binres.50 = insertvalue %bsl.Value { i8 3, [7 x i8] zeroinitializer, i64 0 }, i64 %sum.48, 2
  store %bsl.Value %binres.50, ptr %slotp.37, align 8
  br label %bsl.bin.join.11
bsl.bin.slow.10:
  %st.51 = call i32 @bsl_binary(ptr %rt, i32 0, ptr %slotp.35, ptr %slotp.36, ptr %slotp.37)
  switch i32 %st.51, label %bsl.exit.internal [ i32 0, label %air.cont.13 i32 1, label %bsl.exit.bsl ]
air.cont.13:
  br label %bsl.bin.join.11
bsl.bin.join.11:
  %slotp.52 = getelementptr inbounds %bsl.Value, ptr %slots, i64 4
  %st.53 = call i32 @bsl_global_set(ptr %rt, i32 0, i32 0, ptr %slotp.52)
  switch i32 %st.53, label %bsl.exit.internal [ i32 0, label %air.cont.14 i32 1, label %bsl.exit.bsl ]
air.cont.14:
  %slotp.54 = getelementptr inbounds %bsl.Value, ptr %slots, i64 5
  %st.55 = call i32 @bsl_global_get(ptr %rt, i32 0, i32 0, ptr %slotp.54)
  switch i32 %st.55, label %bsl.exit.internal [ i32 0, label %air.cont.15 i32 1, label %bsl.exit.bsl ]
air.cont.15:
  %slotp.56 = getelementptr inbounds %bsl.Value, ptr %slots, i64 5
  %retv.57 = load %bsl.Value, ptr %slotp.56, align 8
  store %bsl.Value %retv.57, ptr %bsl.retval, align 8
  br label %bsl.exit.ok
bsl.exit.ok:
  call void @bsl_safepoint(ptr %rt)
  %outnull.58 = icmp eq ptr %out, null
  br i1 %outnull.58, label %bsl.exit.ok.ret, label %bsl.exit.ok.write
bsl.exit.ok.write:
  %ret.59 = load %bsl.Value, ptr %bsl.retval, align 8
  store %bsl.Value %ret.59, ptr %out, align 8
  br label %bsl.exit.ok.ret
bsl.exit.ok.ret:
  call void @bsl_frame_pop(ptr %rt)
  ret i32 0
bsl.exit.bsl:
  call void @bsl_safepoint(ptr %rt)
  call void @bsl_frame_pop(ptr %rt)
  ret i32 1
bsl.exit.internal:
  call void @bsl_safepoint(ptr %rt)
  call void @bsl_frame_pop(ptr %rt)
  ret i32 2
}
