build:
	cmake -B build
	cmake --build build -j

run *ARGS:
	./build/kaukana {{ARGS}}
