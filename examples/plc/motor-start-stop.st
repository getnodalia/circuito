(* A motor with a start/stop seal-in, a three second delay before the contactor pulls in,
   and a counter of the starts. Written for Circuito's examples. *)
PROGRAM motor
  VAR_INPUT
    start_pb : BOOL;   (* normally open push button *)
    stop_pb  : BOOL;   (* normally closed, TRUE when pressed here *)
    overload : BOOL;
  END_VAR
  VAR_OUTPUT
    contactor : BOOL;
    starts    : INT;
    ready     : BOOL;
  END_VAR
  VAR
    run_latch : SR;
    delay     : TON;
    edge      : R_TRIG;
    count     : CTU;
  END_VAR

  run_latch(S1 := start_pb AND NOT overload, R := stop_pb OR overload);
  delay(IN := run_latch.Q1, PT := T#3s);
  contactor := delay.Q;
  edge(CLK := contactor);
  count(CU := edge.Q, R := FALSE, PV := 100);
  starts := count.CV;
  ready := NOT run_latch.Q1;
END_PROGRAM
