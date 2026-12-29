# trap: EXIT, signals, reset in subshells, trap during wait, exit status kept
sh -c 'trap "echo bye" EXIT; echo work'
sh -c 'trap "echo bye \$?" EXIT; exit 3'; echo "status $?"
sh -c 'trap "echo caught" USR1; kill -USR1 $$; echo after'
sh -c 'trap "echo term; exit 9" TERM; kill -TERM $$; echo unreachable'; echo $?
sh -c 'trap "" TERM; kill -TERM $$; echo ignored; sh -c "kill -TERM \$\$; echo inherited"'
sh -c 'trap "echo x" INT; trap - INT; kill -INT $$; echo unreachable'; echo $?
sh -c 'trap "echo parent" EXIT; (echo sub); echo end'
sh -c 'kill -9 $$'; echo $?
sh -c 'trap "echo got usr1" USR1; (sleep 0.1; kill -USR1 $$) & wait $!; echo "wait $?"; wait; echo done'
sh -c 'trap "echo a" EXIT; trap "echo b" EXIT; :'
sh -c 'trap "echo one" USR1; trap "echo two" USR2; trap' | sort
