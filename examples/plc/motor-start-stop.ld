(* The motor of motor-start-stop.st drawn as a ladder: a seal-in latch, a three second delay
   before the contactor, a start counter and a ready lamp. The tests run both files on the same
   inputs and compare them scan by scan. Written for Circuito's examples. *)
LADDER motor
  VAR_INPUT
    start_pb : BOOL;
    stop_pb  : BOOL;
    overload : BOOL;
  END_VAR
  VAR_OUTPUT
    contactor : BOOL;
    ready     : BOOL;
  END_VAR
  VAR
    run_latch : SR;
    delay     : TON;
    edge      : R_TRIG;
    count     : CTU;
  END_VAR

  (* start, unless overloaded, sets the latch; stop or overload resets it *)
  RUNG
    start_pb /overload BOX SR run_latch ( R := stop_pb OR overload )
  END_RUNG

  RUNG
    run_latch.Q1 BOX TON delay ( PT := T#3s ) -> ( contactor )
  END_RUNG

  RUNG
    contactor BOX R_TRIG edge BOX CTU count ( R := FALSE, PV := 100 )
  END_RUNG

  RUNG
    /run_latch.Q1 -> ( ready )
  END_RUNG
END_LADDER
