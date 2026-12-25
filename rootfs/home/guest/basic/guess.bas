10 REM Guess a number from 1 to 100
20 LET S = RND(100) + 1
30 LET T = 0
40 PRINT "I picked a number from 1 to 100."
50 INPUT G
60 LET T = T + 1
70 IF G < S THEN PRINT "Higher"
80 IF G > S THEN PRINT "Lower"
90 IF G <> S THEN GOTO 50
100 PRINT "Got it in "; T; " tries."
