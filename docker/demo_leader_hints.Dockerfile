FROM demo-base AS demo-builder

RUN printf '%s\n' \
    'flyline key bind Ctrl+x always=setLeaderKey' \
    "flyline key bind --label 'git status' Ctrl+f 'leaderKeyActive=clearBuffer+insertString(git status)'" \
    "flyline key bind --label 'git commit' g 'leaderKeyActive=clearBuffer+insertString(git commit -m )'" \
    'flyline key --leader-hints' \
    >> /home/john/.bashrc

COPY tapes/demo_leader_hints.tape .

RUN faketime @1771881894 /home/john/bin/evp demo_leader_hints.tape

FROM scratch
COPY --from=demo-builder /app/*.gif  /app/*.svg /
