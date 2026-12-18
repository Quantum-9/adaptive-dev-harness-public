git_env_names=$(awk 'BEGIN {
	for (name in ENVIRON)
		if (toupper(name) ~ /^GIT_[A-Z0-9_]*$/) print name
}')
for git_env_name in $git_env_names; do
	unset "$git_env_name"
done
GIT_NO_REPLACE_OBJECTS=1
GIT_GRAFT_FILE=/dev/null/none
export GIT_NO_REPLACE_OBJECTS GIT_GRAFT_FILE
