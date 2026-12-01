const TRIVIA_PACKS = [
  {
    key: "general",
    get name() { return t("ui.trivia-pack-general"); },
    questions: [
      { q: "How many continents are there?", a: "7", wrong: ["5", "6", "8"] },
      { q: "What is the largest ocean on Earth?", a: "Pacific", wrong: ["Atlantic", "Indian", "Arctic"] },
      { q: "How many sides does a hexagon have?", a: "6", wrong: ["5", "7", "8"] },
      { q: "Which planet is known as the Red Planet?", a: "Mars", wrong: ["Venus", "Jupiter", "Mercury"] },
      { q: "At what temperature in degrees Celsius does water freeze?", a: "0", wrong: ["32", "-10", "100"] },
      { q: "How many minutes are in a full day?", a: "1,440", wrong: ["1,240", "1,600", "2,400"] },
      { q: "Which language has the most native speakers?", a: "Mandarin Chinese", wrong: ["English", "Spanish", "Hindi"] },
      { q: "What is the hardest natural substance?", a: "Diamond", wrong: ["Quartz", "Granite", "Iron"] },
      { q: "How many strings does a standard guitar have?", a: "6", wrong: ["4", "5", "7"] },
      { q: "What color do you get by mixing blue and yellow paint?", a: "Green", wrong: ["Purple", "Orange", "Brown"] },
      { q: "What is the smallest prime number?", a: "2", wrong: ["1", "3", "0"] },
      { q: "In which country are the pyramids of Giza?", a: "Egypt", wrong: ["Mexico", "Peru", "Sudan"] },
      { q: "How many players does a soccer team have on the field at once?", a: "11", wrong: ["9", "10", "12"] },
      { q: "What is the capital of Japan?", a: "Tokyo", wrong: ["Kyoto", "Osaka", "Seoul"] },
      { q: "What is the largest animal on Earth?", a: "Blue whale", wrong: ["African elephant", "Sperm whale", "Giraffe"] },
      { q: "How many hours are in a week?", a: "168", wrong: ["148", "160", "186"] },
      { q: "Which gas do plants take in from the air to make their food?", a: "Carbon dioxide", wrong: ["Oxygen", "Nitrogen", "Helium"] },
      { q: "What do honeybees make from flower nectar?", a: "Honey", wrong: ["Silk", "Maple syrup", "Milk"] },
      { q: "Which month has the fewest days?", a: "February", wrong: ["April", "June", "November"] },
      { q: "What is the tallest mountain above sea level?", a: "Mount Everest", wrong: ["K2", "Kilimanjaro", "Mont Blanc"] },
    ],
  },
  {
    key: "science",
    get name() { return t("ui.trivia-pack-science"); },
    questions: [
      { q: "What is the chemical symbol for gold?", a: "Au", wrong: ["Ag", "Gd", "Go"] },
      { q: "Which planet is closest to the Sun?", a: "Mercury", wrong: ["Venus", "Mars", "Earth"] },
      { q: "How many bones are in the adult human body?", a: "206", wrong: ["186", "212", "250"] },
      { q: "What is H2O better known as?", a: "Water", wrong: ["Salt", "Hydrogen peroxide", "Ammonia"] },
      { q: "Which part of a cell holds most of its DNA?", a: "The nucleus", wrong: ["The membrane", "The ribosome", "The cytoplasm"] },
      { q: "What force keeps the planets in orbit around the Sun?", a: "Gravity", wrong: ["Magnetism", "Friction", "Static electricity"] },
      { q: "Which planet has the biggest, brightest rings?", a: "Saturn", wrong: ["Mars", "Mercury", "Venus"] },
      { q: "At sea level, water boils at how many degrees Celsius?", a: "100", wrong: ["90", "110", "212"] },
      { q: "What is the closest star to Earth?", a: "The Sun", wrong: ["Proxima Centauri", "Sirius", "Polaris"] },
      { q: "Which organ pumps blood around the body?", a: "The heart", wrong: ["The lungs", "The liver", "The kidneys"] },
      { q: "Which gas makes up most of Earth's air?", a: "Nitrogen", wrong: ["Oxygen", "Carbon dioxide", "Argon"] },
      { q: "How many legs does a spider have?", a: "8", wrong: ["6", "10", "12"] },
      { q: "What do you call an animal that eats only plants?", a: "Herbivore", wrong: ["Carnivore", "Omnivore", "Insectivore"] },
      { q: "What is the largest planet in our solar system?", a: "Jupiter", wrong: ["Saturn", "Neptune", "Earth"] },
      { q: "Light travels fastest through which of these?", a: "Empty space", wrong: ["Water", "Glass", "Diamond"] },
      { q: "Which metal is a liquid at room temperature?", a: "Mercury", wrong: ["Lead", "Tin", "Aluminum"] },
      { q: "What is the center of an atom called?", a: "The nucleus", wrong: ["The orbit", "The shell", "The electron"] },
      { q: "Which blood cells fight infection?", a: "White blood cells", wrong: ["Red blood cells", "Platelets", "Nerve cells"] },
      { q: "About how long does Earth take to go once around the Sun?", a: "365 days", wrong: ["30 days", "24 hours", "100 days"] },
      { q: "What do caterpillars grow into?", a: "Butterflies or moths", wrong: ["Beetles", "Dragonflies", "Bees"] },
    ],
  },
  {
    key: "geography",
    get name() { return t("ui.trivia-pack-geography"); },
    questions: [
      { q: "What is the capital of Australia?", a: "Canberra", wrong: ["Sydney", "Melbourne", "Perth"] },
      { q: "Which is the longest river in South America?", a: "Amazon", wrong: ["Paraná", "Orinoco", "Magdalena"] },
      { q: "Which is the largest country by area?", a: "Russia", wrong: ["Canada", "China", "United States"] },
      { q: "What is the capital of Canada?", a: "Ottawa", wrong: ["Toronto", "Vancouver", "Montreal"] },
      { q: "What is the largest hot desert in the world?", a: "Sahara", wrong: ["Gobi", "Kalahari", "Mojave"] },
      { q: "Mount Kilimanjaro is in which country?", a: "Tanzania", wrong: ["Kenya", "Uganda", "Ethiopia"] },
      { q: "What is the capital of Italy?", a: "Rome", wrong: ["Milan", "Venice", "Naples"] },
      { q: "Which ocean lies between Africa and Australia?", a: "Indian Ocean", wrong: ["Atlantic Ocean", "Pacific Ocean", "Arctic Ocean"] },
      { q: "Which country is shaped like a boot?", a: "Italy", wrong: ["Greece", "Spain", "Portugal"] },
      { q: "What is the smallest country in the world?", a: "Vatican City", wrong: ["Monaco", "San Marino", "Liechtenstein"] },
      { q: "Which river flows through Cairo?", a: "Nile", wrong: ["Congo", "Niger", "Zambezi"] },
      { q: "What is the capital of Spain?", a: "Madrid", wrong: ["Barcelona", "Seville", "Lisbon"] },
      { q: "Which US state is made up entirely of islands?", a: "Hawaii", wrong: ["Alaska", "Florida", "Rhode Island"] },
      { q: "The Andes mountains run along which continent?", a: "South America", wrong: ["Africa", "Asia", "Europe"] },
      { q: "What is the capital of Brazil?", a: "Brasília", wrong: ["Rio de Janeiro", "São Paulo", "Salvador"] },
      { q: "In which country is the city of Marrakesh?", a: "Morocco", wrong: ["Egypt", "Tunisia", "Algeria"] },
      { q: "Which sea lies between southern Europe and North Africa?", a: "Mediterranean Sea", wrong: ["Red Sea", "Black Sea", "Baltic Sea"] },
      { q: "What is the largest island in the world?", a: "Greenland", wrong: ["Madagascar", "Borneo", "New Guinea"] },
      { q: "What is the capital of South Korea?", a: "Seoul", wrong: ["Busan", "Incheon", "Pyongyang"] },
      { q: "In which country is the city of Kyoto?", a: "Japan", wrong: ["China", "South Korea", "Vietnam"] },
    ],
  },
  {
    key: "screen",
    get name() { return t("ui.trivia-pack-screen"); },
    questions: [
      { q: "In which film does a great white shark menace Amity Island?", a: "Jaws", wrong: ["Deep Blue Sea", "The Meg", "Piranha"] },
      { q: "\"May the Force be with you\" comes from which film series?", a: "Star Wars", wrong: ["Star Trek", "Dune", "Avatar"] },
      { q: "Who directed Jurassic Park (1993)?", a: "Steven Spielberg", wrong: ["James Cameron", "George Lucas", "Ridley Scott"] },
      { q: "In the 1939 film The Wizard of Oz, what are Dorothy's slippers made of?", a: "Rubies", wrong: ["Silver", "Glass", "Emeralds"] },
      { q: "Which film won the first Academy Award for Best Animated Feature?", a: "Shrek", wrong: ["Toy Story", "Monsters, Inc.", "Finding Nemo"] },
      { q: "Which hobbit sets out to destroy the One Ring in The Lord of the Rings?", a: "Frodo", wrong: ["Bilbo", "Merry", "Pippin"] },
      { q: "In Toy Story, what is the cowboy doll called?", a: "Woody", wrong: ["Buzz", "Rex", "Slinky"] },
      { q: "Which show is set in the town of Hawkins, Indiana?", a: "Stranger Things", wrong: ["Riverdale", "Twin Peaks", "Gravity Falls"] },
      { q: "In Friends, what is the coffee shop called?", a: "Central Perk", wrong: ["Monk's Cafe", "The Max", "Luke's Diner"] },
      { q: "Which school does Harry Potter attend?", a: "Hogwarts", wrong: ["Durmstrang", "Beauxbatons", "Ilvermorny"] },
      { q: "In Finding Nemo, what kind of fish is Nemo?", a: "Clownfish", wrong: ["Blue tang", "Pufferfish", "Angelfish"] },
      { q: "Who played Iron Man in the Marvel films that began in 2008?", a: "Robert Downey Jr.", wrong: ["Chris Evans", "Chris Hemsworth", "Mark Ruffalo"] },
      { q: "Which film features a DeLorean time machine?", a: "Back to the Future", wrong: ["The Terminator", "Looper", "The Time Machine"] },
      { q: "In The Simpsons, what is the family's hometown called?", a: "Springfield", wrong: ["Shelbyville", "Quahog", "South Park"] },
      { q: "In which city is Breaking Bad set?", a: "Albuquerque", wrong: ["Phoenix", "El Paso", "Las Vegas"] },
      { q: "Which animated film features a snowman named Olaf?", a: "Frozen", wrong: ["Tangled", "Moana", "Brave"] },
      { q: "In The Matrix, which pill does Neo take?", a: "The red pill", wrong: ["The blue pill", "The green pill", "The white pill"] },
      { q: "Which series is fought over the Iron Throne?", a: "Game of Thrones", wrong: ["The Witcher", "Vikings", "The Last Kingdom"] },
      { q: "What is the hidden African nation in Black Panther called?", a: "Wakanda", wrong: ["Zamunda", "Genovia", "Latveria"] },
      { q: "In The Lion King, what kind of animal is Pumbaa?", a: "A warthog", wrong: ["A meerkat", "A hyena", "A baboon"] },
    ],
  },
  {
    key: "music",
    get name() { return t("ui.trivia-pack-music"); },
    questions: [
      { q: "How many keys does a standard piano have?", a: "88", wrong: ["76", "61", "92"] },
      { q: "Which band released the album Abbey Road?", a: "The Beatles", wrong: ["The Rolling Stones", "Queen", "Pink Floyd"] },
      { q: "Who is known as the King of Pop?", a: "Michael Jackson", wrong: ["Elvis Presley", "Prince", "Justin Timberlake"] },
      { q: "How many lines are in a musical staff?", a: "5", wrong: ["4", "6", "7"] },
      { q: "Who composed the Moonlight Sonata?", a: "Beethoven", wrong: ["Mozart", "Bach", "Chopin"] },
      { q: "Which singer is known as the Queen of Soul?", a: "Aretha Franklin", wrong: ["Whitney Houston", "Diana Ross", "Tina Turner"] },
      { q: "Freddie Mercury was the lead singer of which band?", a: "Queen", wrong: ["Led Zeppelin", "The Who", "Aerosmith"] },
      { q: "In sheet music, what does forte mean?", a: "Loud", wrong: ["Soft", "Fast", "Slow"] },
      { q: "Which country did ABBA come from?", a: "Sweden", wrong: ["Norway", "Denmark", "Finland"] },
      { q: "How many musicians play in a quartet?", a: "4", wrong: ["3", "5", "8"] },
      { q: "Which of these is a woodwind instrument?", a: "Clarinet", wrong: ["Trumpet", "Violin", "Xylophone"] },
      { q: "What is Elvis Presley's Memphis home called?", a: "Graceland", wrong: ["Neverland", "Paisley Park", "Sun Studio"] },
      { q: "Which rapper was born Marshall Mathers?", a: "Eminem", wrong: ["Jay-Z", "Snoop Dogg", "Drake"] },
      { q: "Who composed The Four Seasons?", a: "Antonio Vivaldi", wrong: ["Johann Sebastian Bach", "George Frideric Handel", "Joseph Haydn"] },
      { q: "What is the highest standard female singing voice?", a: "Soprano", wrong: ["Alto", "Mezzo-soprano", "Contralto"] },
      { q: "Who was the Beatles' drummer on almost all of their records?", a: "Ringo Starr", wrong: ["Paul McCartney", "George Harrison", "John Lennon"] },
      { q: "Bob Marley is best known for which kind of music?", a: "Reggae", wrong: ["Calypso", "Salsa", "Bluegrass"] },
      { q: "In 4/4 time, how many beats does a whole note last?", a: "4", wrong: ["1", "2", "8"] },
      { q: "Which instrument is Yo-Yo Ma famous for playing?", a: "Cello", wrong: ["Violin", "Piano", "Flute"] },
      { q: "How many strings does a standard violin have?", a: "4", wrong: ["5", "6", "3"] },
    ],
  },
];

const TRIVIA_MIXED_PACK = "mixed";
const TRIVIA_OWN_PACK = "own";

function triviaPackChoices() {
  return [
    { key: TRIVIA_MIXED_PACK, name: t("ui.trivia-pack-mixed") },
    ...TRIVIA_PACKS.map(pack => ({ key: pack.key, name: pack.name })),
    { key: TRIVIA_OWN_PACK, name: t("ui.trivia-pack-own") },
  ];
}

function triviaPackQuestions(key) {
  const packs = key === TRIVIA_MIXED_PACK ? TRIVIA_PACKS : TRIVIA_PACKS.filter(pack => pack.key === key);
  return packs.flatMap(pack => pack.questions.map(packQuestion)).filter(Boolean);
}

function triviaPackName(key) {
  const pick = triviaPackChoices().find(choice => choice.key === key);
  return pick ? pick.name : String(key || "");
}

function triviaHostPlays(quiz) {
  return Boolean(quiz) && quiz.pack !== TRIVIA_OWN_PACK;
}

function triviaAnswerers(run, present) {
  if (!run || !run.trivia) return [];
  const here = new Set(present || []);
  return run.participants.filter(id => here.has(id) && (id !== run.starter || triviaHostPlays(run.trivia)));
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = { TRIVIA_PACKS, TRIVIA_MIXED_PACK, TRIVIA_OWN_PACK, triviaPackChoices, triviaPackQuestions, triviaPackName, triviaHostPlays, triviaAnswerers };
}
