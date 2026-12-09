build:
	cmake --build build -j

init:
	cmake -B build

format:
	clang-format main.cpp -i

run *ARGS:
	./build/kaukana {{ARGS}}
