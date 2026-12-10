(* A tank filled by a pump under hysteresis control, with a 4-20 mA level transmitter and a low
   level alarm that waits two seconds before it shows. The unit definitions come first on purpose:
   a unit may be used before or after its definition. Written for Circuito's examples. *)
FUNCTION scale : REAL
  VAR_INPUT ma : REAL; END_VAR
  (* 4 mA is 0 %, 20 mA is 100 %; a broken wire (below 3.8 mA) is read as 0 % too *)
  scale := LIMIT(0.0, (ma - 4.0) * 100.0 / 16.0, 100.0);
END_FUNCTION

FUNCTION_BLOCK hysteresis
  VAR_INPUT value : REAL; on_below : REAL; off_above : REAL; END_VAR
  VAR_OUTPUT active : BOOL; END_VAR
  IF value <= on_below THEN
    active := TRUE;
  ELSIF value >= off_above THEN
    active := FALSE;
  END_IF;
END_FUNCTION_BLOCK

PROGRAM tank
  VAR_INPUT level_ma : REAL; END_VAR
  VAR_OUTPUT
    level_pct : REAL;
    pump      : BOOL;
    low_alarm : BOOL;
  END_VAR
  VAR
    control : hysteresis;
    low     : TON;
  END_VAR

  level_pct := scale(level_ma);
  control(value := level_pct, on_below := 25.0, off_above := 85.0, active => pump);
  low(IN := level_pct < 10.0, PT := T#2s);
  low_alarm := low.Q;
END_PROGRAM
